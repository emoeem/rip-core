//! 数据库备份与恢复（ROADMAP §11.3 P10-5 / SESSION-HANDOFF §十 backup/restore）。
//!
//! 三段式语义，全部走成熟库不手写轮子：
//!
//! 1. 快照：rusqlite `backup` feature（Online Backup API）把源库按页复制出
//!    WAL 一致的独立快照文件。源连接以只读打开（保证对源库零写入，红线
//!    ROADMAP §13）；目标快照写进归档同目录的临时文件。
//! 2. 归档：tar 容器（已 vendor 的 `tar` 0.4，与 plugin-registry P6-4 同款
//!    无压缩口径）。成员：库快照（[`DB_MEMBER`]）、任意附加文件（`extra/`
//!    前缀，备份范围含 rip-data / Artifact 存储时逐文件加入）、以及
//!    [`MANIFEST_MEMBER`]（JSON：逐成员 sha256 + 尺寸 + user_version）。
//!    压缩面（zstd 等）本批不引入：归档完整性由 sha256 承担，体积优化留
//!    P10-5 收口批次按需增量 vendor。
//! 3. 恢复：解包并校验哈希、尺寸及主库完整性；在各目标目录暂存替换文件
//!    和回滚副本，再逐步提交。恢复须离线执行；多文件提交不是崩溃原子的。

use crate::error::{DbError, DbResult};
use data_encoding::HEXLOWER;
use rusqlite::OpenFlags;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 归档内库快照成员名（固定逻辑路径，与源库文件名无关）。
pub const DB_MEMBER: &str = "db/platform.db";

/// 归档内清单成员名。
pub const MANIFEST_MEMBER: &str = "manifest.json";

/// 归档格式版本（结构变更时递增；恢复端拒绝更高版本）。
pub const ARCHIVE_FORMAT_VERSION: u32 = 1;

/// 附加文件在归档内的成员前缀。
pub const EXTRA_PREFIX: &str = "extra";

/// 备份清单（归档内 [`MANIFEST_MEMBER`] 的 JSON 内容）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    /// 归档格式版本。
    pub format_version: u32,
    /// 创建时刻（Unix 毫秒；database 层零外部依赖，不做 ISO 格式化）。
    pub created_at_unix_ms: i64,
    /// 源库路径（记录用，恢复不依赖）。
    pub source_db: String,
    /// 库快照成员名。
    pub db_member: String,
    /// 库快照 sha256（小写 hex）。
    pub db_sha256: String,
    /// 库快照字节数。
    pub db_bytes: u64,
    /// 快照库的 `PRAGMA user_version`（迁移链断言用）。
    pub user_version: i64,
    /// 附加文件条目（顺序与归档内出现顺序无关，按 member 名对账）。
    pub extras: Vec<ExtraEntry>,
}

/// 一个附加文件的清单条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtraEntry {
    /// 归档内成员名（`extra/<文件名>`）。
    pub member: String,
    /// 备份时的原始路径（记录用）。
    pub original_path: String,
    /// 内容 sha256（小写 hex）。
    pub sha256: String,
    /// 字节数。
    pub bytes: u64,
}

/// 备份结果报告。
#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    /// 归档文件路径。
    pub archive_path: PathBuf,
    /// 归档文件字节数。
    pub archive_bytes: u64,
    /// 库快照 sha256（小写 hex）。
    pub db_sha256: String,
    /// 库快照字节数。
    pub db_bytes: u64,
    /// 快照库 `PRAGMA user_version`。
    pub user_version: i64,
    /// 附加文件个数。
    pub extra_count: usize,
}

/// 恢复结果报告。
#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    /// 目标库路径（恢复后的文件）。
    pub dest_db: PathBuf,
    /// 恢复后库文件 sha256（应等于清单 `db_sha256`）。
    pub db_sha256: String,
    /// 恢复后库 `PRAGMA user_version`。
    pub user_version: i64,
    /// `PRAGMA integrity_check` 结果（应为 "ok"）。
    pub integrity: String,
    /// 落盘的附加文件个数（未指定 extras 输出目录则为 0）。
    pub extras_restored: usize,
}

/// 解包校验后的暂存态（库快照 + extras 均已通过哈希与完整性校验）。
struct StagedArchive {
    _guard: tempfile::TempDir,
    manifest: BackupManifest,
    db_staged: PathBuf,
    extras: Vec<(ExtraEntry, PathBuf)>,
}

/// 文件 sha256（流式读取，小写 hex）。
fn sha256_file(path: &Path) -> DbResult<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        bytes += n as u64;
    }
    Ok((HEXLOWER.encode(&hasher.finalize()), bytes))
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

// SQLite 文件名不要求扩展名；短文件及只有 .db 后缀的普通附件也应原样归档。
fn is_sqlite(path: &Path) -> DbResult<bool> {
    let mut header = [0; 16];
    match std::fs::File::open(path)?.read_exact(&mut header) {
        Ok(()) => Ok(&header == b"SQLite format 3\0"),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// 每个库各自包含已提交的 WAL 页。跨库同一时点由调用方停写保证。
fn snapshot_db(source: &Path, snapshot: &Path) -> DbResult<i64> {
    let src = rusqlite::Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    src.busy_timeout(Duration::from_secs(30))?;
    let mut dst = rusqlite::Connection::open(snapshot)?;
    dst.busy_timeout(Duration::from_secs(30))?;
    rusqlite::backup::Backup::new(&src, &mut dst)?.run_to_completion(
        64,
        Duration::from_millis(5),
        None,
    )?;
    let version = dst.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    dst.close().map_err(|(_, e)| e)?;
    Ok(version)
}

/// 备份：在线快照 + tar 归档 + manifest。
///
/// `extra_files` 逐个以 `extra/<文件名>` 成员加入（重名或非普通文件报错）；
/// 备份范围覆盖 rip-data / Artifact 存储时由调用方逐文件列出（目录遍历归
/// CLI/脚本层，库层保持单文件语义）。
pub fn backup_to_archive(
    source_db: &Path,
    archive_path: &Path,
    extra_files: &[PathBuf],
) -> DbResult<BackupReport> {
    if !source_db.is_file() {
        return Err(DbError::Backup(format!(
            "source db not found: {}",
            source_db.display()
        )));
    }
    let parent = parent_dir(archive_path);
    std::fs::create_dir_all(parent)?;
    if archive_path.try_exists()? {
        let output = archive_path.canonicalize()?;
        for input in std::iter::once(source_db).chain(extra_files.iter().map(PathBuf::as_path)) {
            if input.canonicalize()? == output {
                return Err(DbError::Backup(format!(
                    "archive would replace input: {}",
                    input.display()
                )));
            }
        }
    }
    // 临时名只在独占子目录内使用，失败时保留上一次归档。
    let scratch = tempfile::Builder::new()
        .prefix("rp-backup-")
        .tempdir_in(parent)?;
    let snapshot_tmp = scratch.path().join("main");
    let user_version = snapshot_db(source_db, &snapshot_tmp)?;
    let (db_sha256, db_bytes) = sha256_file(&snapshot_tmp)?;

    // 2) 哈希和打包读取同一份暂存内容，不再二次读取正在变化的源文件。
    let mut extras = Vec::new();
    for (index, p) in extra_files.iter().enumerate() {
        if !p.is_file() {
            return Err(DbError::Backup(format!(
                "extra file not found or not a regular file: {}",
                p.display()
            )));
        }
        let name = p.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            DbError::Backup(format!("extra file name not utf-8: {}", p.display()))
        })?;
        let member = format!("{EXTRA_PREFIX}/{name}");
        if extras.iter().any(|e: &ExtraEntry| e.member == member) {
            return Err(DbError::Backup(format!(
                "duplicate extra file name: {name}"
            )));
        }
        let copy = scratch.path().join(index.to_string());
        if is_sqlite(p)? {
            snapshot_db(p, &copy)?;
        } else {
            std::fs::copy(p, &copy)?;
        }
        let (sha, bytes) = sha256_file(&copy)?;
        extras.push(ExtraEntry {
            member,
            original_path: p.display().to_string(),
            sha256: sha,
            bytes,
        });
    }

    let manifest = BackupManifest {
        format_version: ARCHIVE_FORMAT_VERSION,
        created_at_unix_ms: unix_ms(),
        source_db: source_db.display().to_string(),
        db_member: DB_MEMBER.to_string(),
        db_sha256: db_sha256.clone(),
        db_bytes,
        user_version,
        extras,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| DbError::Backup(format!("manifest serialize: {e}")))?;

    // 3) tar 归档：库快照 + extras + manifest。
    let file = tempfile::NamedTempFile::new_in(parent)?;
    let mut builder = tar::Builder::new(file);
    builder
        .append_path_with_name(&snapshot_tmp, DB_MEMBER)
        .map_err(|e| DbError::Backup(format!("tar append db: {e}")))?;
    for (index, e) in manifest.extras.iter().enumerate() {
        builder
            .append_path_with_name(scratch.path().join(index.to_string()), &e.member)
            .map_err(|e| DbError::Backup(format!("tar append extra: {e}")))?;
    }
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest_json.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(
            &mut header,
            MANIFEST_MEMBER,
            std::io::Cursor::new(&manifest_json),
        )
        .map_err(|e| DbError::Backup(format!("tar append manifest: {e}")))?;
    let archive_file = builder
        .into_inner()
        .map_err(|e| DbError::Backup(format!("tar finish: {e}")))?;
    archive_file.as_file().sync_all()?;
    let archive_bytes = archive_file.as_file().metadata()?.len();
    archive_file.persist(archive_path).map_err(|e| e.error)?;

    Ok(BackupReport {
        archive_path: archive_path.to_path_buf(),
        archive_bytes,
        db_sha256,
        db_bytes,
        user_version,
        extra_count: manifest.extras.len(),
    })
}

/// 解包归档到暂存目录并全量校验（成员名安全、逐成员 sha256/尺寸、清单
/// 版本、库快照 integrity_check 与 user_version 对账）。
///
/// 暂存目录随返回对象释放。
fn extract_and_verify(archive_path: &Path) -> DbResult<StagedArchive> {
    if !archive_path.is_file() {
        return Err(DbError::Restore(format!(
            "archive not found: {}",
            archive_path.display()
        )));
    }
    let guard = tempfile::Builder::new().prefix("rp-verify-").tempdir()?;
    let staging = guard.path();
    let ar = std::fs::File::open(archive_path)?;
    let mut archive = tar::Archive::new(ar);
    let mut staged: Vec<String> = Vec::new();
    for entry in archive
        .entries()
        .map_err(|e| DbError::Restore(format!("tar read: {e}")))?
    {
        let mut entry = entry.map_err(|e| DbError::Restore(format!("tar entry: {e}")))?;
        let raw = entry
            .path()
            .map_err(|e| DbError::Restore(format!("tar path: {e}")))?
            .to_path_buf();
        // 成员名安全：拒绝绝对路径与 .. 越界（归档属不可信输入）。
        if raw.is_absolute()
            || raw
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(DbError::Restore(format!(
                "unsafe archive member path: {}",
                raw.display()
            )));
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let flat = flatten_member(&raw)?;
        let out = staging.join(&flat);
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut f)?;
        staged.push(flat);
    }
    if !staged.iter().any(|m| m == MANIFEST_MEMBER) {
        return Err(DbError::Restore(format!(
            "archive missing {MANIFEST_MEMBER}"
        )));
    }
    let manifest_raw = std::fs::read(staging.join(MANIFEST_MEMBER))?;
    let manifest: BackupManifest = serde_json::from_slice(&manifest_raw)
        .map_err(|e| DbError::Restore(format!("manifest parse: {e}")))?;
    if manifest.format_version > ARCHIVE_FORMAT_VERSION {
        return Err(DbError::Restore(format!(
            "archive format {} newer than supported {}",
            manifest.format_version, ARCHIVE_FORMAT_VERSION
        )));
    }

    // 库快照校验：成员在场 + sha256 + 尺寸 + integrity_check + user_version。
    let db_flat = flatten_member(Path::new(&manifest.db_member))?;
    if !staged.contains(&db_flat) {
        return Err(DbError::Restore(format!(
            "archive missing db member {}",
            manifest.db_member
        )));
    }
    let db_staged = staging.join(&db_flat);
    let (sha, bytes) = sha256_file(&db_staged)?;
    if sha != manifest.db_sha256 {
        return Err(DbError::Restore(format!(
            "db member sha256 mismatch: manifest {} actual {sha}",
            manifest.db_sha256
        )));
    }
    if bytes != manifest.db_bytes {
        return Err(DbError::Restore(format!(
            "db member size mismatch: manifest {} actual {bytes}",
            manifest.db_bytes
        )));
    }
    let snap = rusqlite::Connection::open_with_flags(
        &db_staged,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let integrity: String = snap.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(DbError::Restore(format!(
            "staged snapshot integrity_check: {integrity}"
        )));
    }
    let user_version: i64 = snap.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if user_version != manifest.user_version {
        return Err(DbError::Restore(format!(
            "snapshot user_version {user_version} != manifest {}",
            manifest.user_version
        )));
    }

    // extras 逐成员校验（清单声明制：归档里多出的成员不拦截，缺失或哈希
    // 不符必拦）。
    let mut verified_extras = Vec::new();
    for e in &manifest.extras {
        let flat = flatten_member(Path::new(&e.member))?;
        let p = staging.join(&flat);
        if !staged.contains(&flat) {
            return Err(DbError::Restore(format!(
                "archive missing extra member {}",
                e.member
            )));
        }
        let (sha, bytes) = sha256_file(&p)?;
        if sha != e.sha256 || bytes != e.bytes {
            return Err(DbError::Restore(format!(
                "extra member {} sha256/size mismatch",
                e.member
            )));
        }
        verified_extras.push((e.clone(), p));
    }
    Ok(StagedArchive {
        _guard: guard,
        manifest,
        db_staged,
        extras: verified_extras,
    })
}

/// 校验归档（不做恢复替换）：清单逐成员哈希 + 库快照完整性全过即返回清单。
pub fn verify_archive(archive_path: &Path) -> DbResult<BackupManifest> {
    let staged = extract_and_verify(archive_path)?;
    Ok(staged.manifest)
}

/// 恢复：校验并暂存所有目标后逐个替换；提交失败时尝试回滚。
///
/// - `extras_out`：`Some(dir)` 时把已校验 extras 逐个复制进该目录（按
///   `extra/<文件名>` 的文件名落盘）；`None` 则只恢复库文件。
/// - SQLite 文件的旧侧车纳入同一恢复计划。目标数据库须关闭所有连接。
pub fn restore_from_archive(
    archive_path: &Path,
    dest_db: &Path,
    extras_out: Option<&Path>,
) -> DbResult<RestoreReport> {
    let staged = extract_and_verify(archive_path)?;
    let archive = archive_path.canonicalize()?;
    let mut changes = Vec::new();
    let mut targets = std::collections::HashSet::new();
    let mut extras_restored = 0usize;
    if let Some(dir) = extras_out {
        for (e, staged_path) in &staged.extras {
            let name = e
                .member
                .strip_prefix("extra/")
                .filter(|name| {
                    matches!(
                        Path::new(name).components().collect::<Vec<_>>().as_slice(),
                        [std::path::Component::Normal(_)]
                    ) && !name.contains(['/', '\\'])
                })
                .ok_or_else(|| DbError::Restore(format!("invalid extra member {}", e.member)))?;
            plan_restore_file(
                &mut changes,
                &mut targets,
                &archive,
                &dir.join(name),
                Some(staged_path),
            )?;
            if is_sqlite(staged_path)? {
                plan_sidecars(&mut changes, &mut targets, &archive, &dir.join(name))?;
            }
            extras_restored += 1;
        }
    }
    plan_sidecars(&mut changes, &mut targets, &archive, dest_db)?;
    plan_restore_file(
        &mut changes,
        &mut targets,
        &archive,
        dest_db,
        Some(&staged.db_staged),
    )?;
    commit_restore(changes)?;
    Ok(RestoreReport {
        dest_db: dest_db.to_path_buf(),
        db_sha256: staged.manifest.db_sha256,
        user_version: staged.manifest.user_version,
        integrity: "ok".to_string(),
        extras_restored,
    })
}

fn commit_restore(mut changes: Vec<RestoreFile>) -> DbResult<()> {
    for i in 0..changes.len() {
        if let Err(error) = changes[i].apply() {
            let mut recovery = Vec::new();
            for change in changes.drain(..i).rev() {
                if let Err(error) = change.rollback() {
                    recovery.push(error);
                }
            }
            return Err(DbError::Restore(if recovery.is_empty() {
                format!("commit failed; changes rolled back: {error}")
            } else {
                format!(
                    "commit failed: {error}; rollback incomplete: {}",
                    recovery.join("; ")
                )
            }));
        }
    }
    Ok(())
}

struct RestoreFile {
    target: PathBuf,
    scratch: tempfile::TempDir,
    install: bool,
    existed: bool,
}

impl RestoreFile {
    fn apply(&self) -> std::io::Result<()> {
        if self.install {
            std::fs::rename(self.scratch.path().join("new"), &self.target)
        } else {
            std::fs::remove_file(&self.target)
        }
    }

    fn rollback(self) -> Result<(), String> {
        let result = if self.existed {
            std::fs::rename(self.scratch.path().join("old"), &self.target)
        } else {
            std::fs::remove_file(&self.target)
        };
        result.map_err(|e| {
            format!(
                "{}: {e}; recovery directory: {}",
                self.target.display(),
                self.scratch.keep().display()
            )
        })
    }
}

fn plan_restore_file(
    changes: &mut Vec<RestoreFile>,
    targets: &mut std::collections::HashSet<PathBuf>,
    archive: &Path,
    target: &Path,
    source: Option<&Path>,
) -> DbResult<()> {
    let parent = parent_dir(target);
    std::fs::create_dir_all(parent)?;
    let name = target
        .file_name()
        .ok_or_else(|| DbError::Restore(format!("invalid destination {}", target.display())))?;
    let target = parent.canonicalize()?.join(name);
    if target == archive || !targets.insert(target.clone()) {
        return Err(DbError::Restore(format!(
            "conflicting restore destination: {}",
            target.display()
        )));
    }
    let existed = match target.symlink_metadata() {
        Ok(meta) if meta.is_file() => true,
        Ok(_) => {
            return Err(DbError::Restore(format!(
                "destination is not a regular file: {}",
                target.display()
            )))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    if !existed && source.is_none() {
        return Ok(());
    }
    let scratch = tempfile::Builder::new()
        .prefix(".rp-restore-")
        .tempdir_in(parent)?;
    if existed {
        std::fs::hard_link(&target, scratch.path().join("old"))?;
    }
    if let Some(source) = source {
        let new = scratch.path().join("new");
        std::fs::copy(source, &new)?;
        std::fs::File::open(new)?.sync_all()?;
    }
    changes.push(RestoreFile {
        target,
        scratch,
        install: source.is_some(),
        existed,
    });
    Ok(())
}

fn plan_sidecars(
    changes: &mut Vec<RestoreFile>,
    targets: &mut std::collections::HashSet<PathBuf>,
    archive: &Path,
    db: &Path,
) -> DbResult<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = db.as_os_str().to_os_string();
        name.push(suffix);
        plan_restore_file(changes, targets, archive, Path::new(&name), None)?;
    }
    Ok(())
}

/// tar 成员路径展平成暂存文件名（`/` -> `__`），已在上游做安全校验。
fn flatten_member(p: &Path) -> DbResult<String> {
    let parts: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        return Err(DbError::Restore(format!(
            "unsafe archive member path: {}",
            p.display()
        )));
    }
    Ok(parts.join("__"))
}

/// Unix 毫秒（manifest 时间戳用）。
fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_failure_restores_replaced_and_removes_new_files() {
        let scratch = tempfile::tempdir().unwrap();
        let path = |name: &str| scratch.path().join(name);
        std::fs::write(path("existing"), b"original").unwrap();
        std::fs::write(path("source"), b"replacement").unwrap();
        let mut changes = Vec::new();
        let mut targets = std::collections::HashSet::new();
        for name in ["existing", "fresh", "last"] {
            plan_restore_file(
                &mut changes,
                &mut targets,
                &path("archive"),
                &path(name),
                Some(&path("source")),
            )
            .unwrap();
        }
        // Simulate a destination becoming unavailable after preflight.
        std::fs::create_dir(path("last")).unwrap();
        let err = commit_restore(changes).unwrap_err();
        assert!(err.to_string().contains("changes rolled back"), "{err}");
        assert_eq!(std::fs::read(path("existing")).unwrap(), b"original");
        assert!(!path("fresh").exists());
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 3);
    }

    #[test]
    fn flatten_member_rejects_empty_and_normalizes() {
        assert_eq!(
            flatten_member(Path::new("db/platform.db")).unwrap(),
            "db__platform.db"
        );
        assert!(flatten_member(Path::new("")).is_err());
    }

    #[test]
    fn backup_rejects_missing_source() {
        let err = backup_to_archive(Path::new("/nonexistent/x.db"), Path::new("/tmp/x.tar"), &[]);
        assert!(matches!(err, Err(DbError::Backup(_))));
    }
}
