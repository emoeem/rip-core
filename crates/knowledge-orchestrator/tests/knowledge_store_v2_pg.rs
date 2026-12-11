//! PG 侧 conformance：`PostgresKnowledgeStoreV2` 必须逐条满足
//! `knowledge_contracts/tests/knowledge_store_v2_consumable.rs` 里 MemoryStore
//! 承载的同一套语义（workspace 隔离 / 合并后校验 / 有界分页 / 废弃幂等）。
//!
//! 运行：
//!   RP_TEST_PG_DSN=postgres://postgres:pgselftest@127.0.0.1:5432/rip_h1_test \
//!   RP_REQUIRE_PG_TESTS=1 cargo test -p knowledge-orchestrator --test knowledge_store_v2_pg

use domain::kcard::{
    EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust,
    VerificationStatus,
};
use intel_db::{open_pool, run_migrations, PgConfig, PgPool};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::knowledge_store_v2::{
    Deprecation, KnowledgeCardDraft, KnowledgeCardFilter, KnowledgeCardPatch, KnowledgeStoreV2,
    PageRequest, WorkspaceId,
};
use knowledge_orchestrator::PostgresKnowledgeStoreV2;

fn pool() -> Option<PgPool> {
    let dsn = std::env::var("RP_TEST_PG_DSN").ok()?;
    let pool = match open_pool(&PgConfig {
        dsn,
        max_connections: 4,
    }) {
        Ok(pool) => pool,
        Err(error) => {
            if std::env::var("RP_REQUIRE_PG_TESTS").is_ok() {
                panic!("RP_TEST_PG_DSN 不可达且 RP_REQUIRE_PG_TESTS 已设: {error}");
            }
            eprintln!("SKIP: RP_TEST_PG_DSN 不可达 ({error})");
            return None;
        }
    };
    let mut conn = pool.get().ok()?;
    if let Err(error) = run_migrations(&mut conn) {
        if std::env::var("RP_REQUIRE_PG_TESTS").is_ok() {
            panic!("迁移失败: {error}");
        }
        eprintln!("SKIP: 迁移失败 ({error})");
        return None;
    }
    Some(pool)
}

/// 测试间隔离：每个测试一个独立 workspace（共享库不互相打脸）。
fn workspace(label: &str) -> WorkspaceId {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    WorkspaceId::try_new(format!("v2-{label}-{}-{nanos}", std::process::id())).unwrap()
}

fn draft(title: &str) -> KnowledgeCardDraft {
    KnowledgeCardDraft {
        knowledge_type: KnowledgeType::ResearchCase,
        title: title.to_string(),
        summary: String::new(),
        content: format!("body for {title}"),
        structured_content: None,
        confidence: 0.75,
        verification: VerificationStatus::Unverified,
        evidence_level: Some(EvidenceLevel::K1),
        source_trust: SourceTrust::Manual,
        ai_derived: false,
        quality_flags: Vec::<RiskFlag>::new(),
    }
}

#[test]
fn workspace_scope_patch_pagination_and_deprecation() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool);
    let alpha = workspace("alpha");
    let beta = workspace("beta");
    let card = store.create(&alpha, draft("alpha card")).unwrap();

    // 作用域：同 ID 跨 workspace 一律 NotFound（不泄露存在性）。
    assert_eq!(store.get(&alpha, &card.id).unwrap().title, "alpha card");
    assert!(matches!(
        store.get(&beta, &card.id),
        Err(ContractError::NotFound { .. })
    ));

    // patch 生效（含 structured_content 覆盖）。
    let updated = store
        .update(
            &alpha,
            &card.id,
            KnowledgeCardPatch {
                title: Some("updated".to_string()),
                structured_content: Some(Some(serde_json::json!({"source":"test"}))),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "updated");
    assert_eq!(
        updated.structured_content,
        Some(serde_json::json!({"source":"test"}))
    );

    // 有界分页 + next_offset。
    let _second = store.create(&alpha, draft("second")).unwrap();
    let first_page = store
        .list(
            &alpha,
            &KnowledgeCardFilter::default(),
            PageRequest::try_new(0, 1).unwrap(),
        )
        .unwrap();
    assert_eq!(first_page.items.len(), 1);
    assert_eq!(first_page.next_offset, Some(1));

    // 废弃：状态转移 + append-only 日志只追加一次。
    let audit = Deprecation {
        actor: "reviewer-1".to_string(),
        reason: "superseded by a verified record".to_string(),
    };
    let deprecated = store.deprecate(&alpha, &card.id, &audit).unwrap();
    assert_eq!(deprecated.review_status, ReviewStatus::Deprecated);
    store.deprecate(&alpha, &card.id, &audit).unwrap();
    assert_eq!(append_only_log_entries(&store, &alpha, &card.id), 1);

    // 墓碑默认隐藏；显式要 DEPRECATED 才出现在列表里。
    let active = store
        .list(
            &alpha,
            &KnowledgeCardFilter::default(),
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(active.items.len(), 1);
    let tombstones = store
        .list(
            &alpha,
            &KnowledgeCardFilter {
                review_status: Some(ReviewStatus::Deprecated),
                ..KnowledgeCardFilter::default()
            },
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(tombstones.items.len(), 1);
    assert_eq!(tombstones.items[0].id, card.id);
}

#[test]
fn nullable_fields_round_trip_through_patch() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool);
    let scope = workspace("nullable");
    let card = store.create(&scope, draft("nullable")).unwrap();

    // Some(Some(Value::Null)) 与 None 在 JSONB 列上必须可区分。
    let with_payload = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                structured_content: Some(Some(serde_json::Value::Null)),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert_eq!(
        with_payload.structured_content,
        Some(serde_json::Value::Null)
    );

    let cleared = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                structured_content: Some(None),
                evidence_level: Some(None),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert!(cleared.structured_content.is_none());
    assert!(cleared.evidence_level.is_none());
}

#[test]
fn merged_record_validation_blocks_agent_derived_without_marker() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool);
    let scope = workspace("merged");
    let card = store.create(&scope, draft("merged")).unwrap();

    // patch 只改 source_trust，但合并后的记录 ai_derived=false → 必须拒。
    let error = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                source_trust: Some(SourceTrust::AgentDerived),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap_err();
    assert!(matches!(error, ContractError::Invalid { .. }), "{error:?}");

    // 库里状态未被半途写坏（事务回滚）。
    let intact = store.get(&scope, &card.id).unwrap();
    assert_eq!(intact.source_trust, SourceTrust::Manual);

    // 同一次 patch 里同时给 marker 才成功（合并后语义一致）。
    let fixed = store
        .update(
            &scope,
            &card.id,
            KnowledgeCardPatch {
                source_trust: Some(SourceTrust::AgentDerived),
                ai_derived: Some(true),
                ..KnowledgeCardPatch::default()
            },
        )
        .unwrap();
    assert_eq!(fixed.source_trust, SourceTrust::AgentDerived);
    assert!(fixed.ai_derived);
}

#[test]
fn filters_are_typed_and_storage_vocabulary_is_fail_closed() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool);
    let scope = workspace("filter");

    let mut verified = draft("verified");
    verified.verification = VerificationStatus::Verified;
    let verified_card = store.create(&scope, verified).unwrap();
    let plain = store.create(&scope, draft("plain")).unwrap();

    let only_verified = store
        .list(
            &scope,
            &KnowledgeCardFilter {
                verified_only: true,
                ..KnowledgeCardFilter::default()
            },
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(only_verified.items.len(), 1);
    assert_eq!(only_verified.items[0].id, verified_card.id);

    let by_type = store
        .list(
            &scope,
            &KnowledgeCardFilter {
                knowledge_type: Some(KnowledgeType::ResearchCase),
                ..KnowledgeCardFilter::default()
            },
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert_eq!(by_type.items.len(), 2);

    // 不存在的类型过滤为空（不是全量）。
    let none = store
        .list(
            &scope,
            &KnowledgeCardFilter {
                knowledge_type: Some(KnowledgeType::FixMethod),
                ..KnowledgeCardFilter::default()
            },
            PageRequest::try_new(0, 10).unwrap(),
        )
        .unwrap();
    assert!(none.items.is_empty());

    // 分页越界读返回空页且无 next_offset。
    let beyond = store
        .list(
            &scope,
            &KnowledgeCardFilter::default(),
            PageRequest::try_new(9, 5).unwrap(),
        )
        .unwrap();
    assert!(beyond.items.is_empty());
    assert_eq!(beyond.next_offset, None);
    let _ = plain;
}

/// 直接数库里的审核日志行数（幂等判据必须看库，不看返回值）。
fn append_only_log_entries(
    store: &PostgresKnowledgeStoreV2,
    workspace: &WorkspaceId,
    card: &KnowledgeCardId,
) -> i64 {
    let _ = (store, workspace);
    let dsn = std::env::var("RP_TEST_PG_DSN").expect("pool() 已确认 DSN 存在");
    let mut client = postgres::Client::connect(&dsn, postgres::NoTls).expect("connect");
    client
        .query_one(
            "SELECT COUNT(*) FROM knowledge_review_log WHERE knowledge_id = $1",
            &[&card.as_str()],
        )
        .expect("count")
        .get(0)
}

#[test]
fn concurrent_updates_serialize_on_row_lock_without_lost_writes() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool.clone());
    let scope = workspace("concurrent");
    let card = store.create(&scope, draft("concurrent")).unwrap();

    // 8 个并发 patch：每个把 summary 换成自己的序号。行锁串行化后，
    // 最终值必须是某一个完整写入，且日志里不留半改（title 始终不变）。
    let mut handles = Vec::new();
    for index in 0..8 {
        let store = store.clone();
        let scope = scope.clone();
        let id = card.id.clone();
        handles.push(std::thread::spawn(move || {
            store
                .update(
                    &scope,
                    &id,
                    KnowledgeCardPatch {
                        summary: Some(format!("writer-{index}")),
                        ..KnowledgeCardPatch::default()
                    },
                )
                .map(|record| record.summary)
        }));
    }
    let mut seen = Vec::new();
    for handle in handles {
        seen.push(
            handle
                .join()
                .expect("线程未 panic")
                .expect("并发 update 全部成功"),
        );
    }
    assert_eq!(seen.len(), 8, "所有并发写都必须成功（行锁等待而非报冲突）");

    let final_record = store.get(&scope, &card.id).unwrap();
    assert!(
        final_record.summary.starts_with("writer-"),
        "{}",
        final_record.summary
    );
    assert_eq!(final_record.title, "concurrent", "未触碰字段不得被并发写坏");
    assert_eq!(final_record.review_status, ReviewStatus::Discovered);
    let _ = pool;
}

#[test]
fn update_reads_under_lock_so_a_concurrent_writer_is_not_lost() {
    let Some(pool) = pool() else { return };
    let store = PostgresKnowledgeStoreV2::new(pool.clone());
    let scope = workspace("lockread");
    let card = store.create(&scope, draft("lockread")).unwrap();

    // 判别力点不在「UPDATE 会等锁」（不带 FOR UPDATE 的 UPDATE 自己也等），
    // 而在**读**：外部事务先锁行并改 summary 但不提交；本 adapter 的 update
    // 若在锁外读，读到的是旧 summary，等锁后整行写回就会把外部写入覆盖掉。
    // 带 FOR UPDATE 时读发生在拿到锁之后，合并基于最新行，外部写入保留。
    let dsn = std::env::var("RP_TEST_PG_DSN").expect("pool() 已确认 DSN");
    let card_id = card.id.as_str().to_string();
    let ws = scope.as_str().to_string();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let mut client = postgres::Client::connect(&dsn, postgres::NoTls).expect("connect");
        let mut tx = client.transaction().expect("begin");
        tx.query_one(
            "SELECT knowledge_id FROM knowledge_cards WHERE knowledge_id = $1 AND workspace_id = $2 FOR UPDATE",
            &[&card_id, &ws],
        )
        .expect("持锁");
        tx.execute(
            "UPDATE knowledge_cards SET summary = 'external-writer' WHERE knowledge_id = $1 AND workspace_id = $2",
            &[&card_id, &ws],
        )
        .expect("外部写 summary");
        ready_tx.send(()).expect("signal ready");
        // 等 adapter 侧进入 update（此时它要么已阻塞在 FOR UPDATE，要么已读到旧值）。
        go_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("等 adapter 起跑");
        std::thread::sleep(std::time::Duration::from_millis(150));
        tx.commit().expect("commit");
    });

    ready_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("等外部持锁");
    let store_for_update = store.clone();
    let scope_for_update = scope.clone();
    let id_for_update = card.id.clone();
    let updater = std::thread::spawn(move || {
        store_for_update.update(
            &scope_for_update,
            &id_for_update,
            KnowledgeCardPatch {
                title: Some("adapter-title".to_string()),
                ..KnowledgeCardPatch::default()
            },
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(120));
    go_tx.send(()).expect("放行 holder");

    let updated = updater
        .join()
        .expect("updater 未 panic")
        .expect("update 成功");
    holder.join().expect("holder 未 panic");
    assert_eq!(updated.title, "adapter-title");

    let final_record = store.get(&scope, &card.id).unwrap();
    assert_eq!(
        final_record.summary, "external-writer",
        "并发写被覆盖：update 的读发生在锁外（丢更新）"
    );
    assert_eq!(final_record.title, "adapter-title");
}
