# F4 · 取证日志（原始命令与输出）

- 采集时间：2026-12-13 14:50–15:45 (+08:00)
- 采集环境：`rustc 1.99.1 (58cf8f9c3 2026-10-13)`；工作树 `/media/emo/code/pensting/rip-core/.agents/worktrees/REQ-2026-002-04-bddd9182`（base `main`，`git log -1` = `2518b001`）
- 原则：**每条结论都能被重跑**。本文件只记录命令与输出，不做解释；解释在 `00` / `01`。

---

## §1 仓库基线实测

### §1.1 许可证白名单实装（10 项，不是 F3 写的 4 项）

```console
$ sed -n '/^\[licenses\]/,/^\[bans\]/p' deny.toml
[licenses]
version = 2
private = { ignore = true }
allow = [
  "MIT", "MIT-0", "Apache-2.0", "Unicode-3.0", "Zlib",
  "ISC",                # WSW-0 POC 批 vendor 增量补录（2026-11-18 评审修订）
  "BSD-2-Clause", "BSD-3-Clause",
  "CDLA-Permissive-2.0",# webpki-roots 0.26.11/1.0.12，Mozilla 根证书库数据许可
  "Unicode-DFS-2016",   # comrak 1.1.0 传递依赖 finl_unicode（PHASE-6A）
]
confidence-threshold = 0.93

[bans]
multiple-versions = "warn"
```

`allow` 计数 = **10**。`ISC` 在列，注释给出出处 `docs/rip3/wsw/04-ADR.md §四.3`。

### §1.2 构建面（vendor 强约束）

```console
$ cat .cargo/config.toml
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"

$ ls vendor | wc -l
511

$ sed -n '45,47p' Cargo.toml
edition = "2021"
rust-version = "1.99"

$ rustc --version
rustc 1.99.1 (58cf8f9c3 2026-10-13)
```

→ 新 crate 必须 vendor 才能构建；MSRV 上限 = **1.99**（实机 1.99.1）。

### §1.3 已定契约面

```console
$ grep -rh '^pub trait ' --include=*.rs crates/ | wc -l
42
```

→ 与 F3 `07-boundary-rules.md` B2「42 个 `pub trait` 签名一律不动」一致。F4 落成 G6 硬门。

### §1.4 reqwest 基线

```console
$ grep -c '^name = "reqwest"' Cargo.lock
1
```

→ 基线就是 1 行（`chromiumoxide` 硬传递）。G5 的判据是「不增加到 2 行」。

### §1.5 已定 comrak 钉法（G8 的先例）

```console
$ sed -n '133p' Cargo.toml
comrak = { version = "=1.1.0", default-features = false }

$ sed -n '17p' crates/report-engine/Cargo.toml
comrak = { workspace = true }
```

→ exact 钉 + 成员 `workspace = true`，这就是 G8 要求的形态。

### §1.6 F3 候选表声明的落点逐个复核

| F3 声明 | 实测 | 结论 |
|---|---|---|
| `workers/python/parsing_worker.py:271` 为长度预算切分缺口 | `:271 def parse_text_tokens(raw: str) -> list[tuple[str, int, str]]:` 仅返回 `[("text", 0, raw)]`；`:206 def parse_html_tokens`；`:274 def build_sections` 只按 heading 分节，**无长度预算切分** | 缺口成立 |
| `crates/workflow-engine/src/collab.rs:393-417` 递归 CTE 环检测 | `:395 fn check_dependency_chain(c: &rusqlite::Connection, dep: &str) -> Result<(), CollabError>`；`:393` 注释「递归 CTE 自 dep 沿链上溯；深度帽 64 超限即判环拒」 | 成立 |
| `crates/wsw-runtime/src/fuzz/backoff.rs:150` fuzz 专用退避 | `:26 pub struct BackoffGate`；`:150 #[test] fn exponential_growth_then_cap()`，`BackoffGate::new(100, 500)` | 成立（且确为 fuzz 专用） |
| `crates/tool-engine/src/adapter/podman_host.rs:174` 只有进程内 slot | `:172 pub fn try_acquire(&self, family: &str) -> Option<FamilyGuard>` → `let mut slots = self.inner.slots.lock()...`；`:233 pub fn try_acquire_for` | 成立，**无跨进程文件锁** |
| `crates/document-router/src/sniff.rs:145` 只有 xlsx 嗅探 | `:145 OfficeSubtype::Xlsx => "xlsx"`；`:201 subtype = Some(OfficeSubtype::Xlsx)`（magic 判定）；全仓无 xlsx 结构化读取 | 成立（Rust 侧确无 xlsx 解析） |
| `crates/intel-db/src/candidate_semantic.rs:14-15` 已是 pgvector | `:14 pub embedding: &'a pgvector::Vector,`；`:15 /// SHA-256 of the normalized embedding input.` | 成立 |
| `crates/intel-db/src/knowledge_graph.rs` 已自研 STIX 导出 | `:1487 pub fn export_approved_stix_objects(` | 成立 |

---

## §2 crates.io 元数据（`versions[0]`，18 条）

采集命令：

```bash
curl -sL "https://crates.io/api/v1/crates/<c>" -H 'User-Agent: rip-core-arch-audit' \
  | python3 -c "import sys,json;d=json.load(sys.stdin);v=d['versions'][0];print(v['num'],v['license'],v['created_at'][:10],v.get('rust_version'))"
```

> **坑（F3 已记录，F4 复现确认）**：`crate.license` 字段为 `null`，许可证必须取 `versions[0].license`。

| crate | 版本 | license | created_at | rust_version | repository |
|---|---|---|---|---|---|
| text-splitter | 0.33.6 | MIT | 2026-11-22 | 1.90.0 | benbrandt/text-splitter |
| calamine | 0.40.0 | MIT | 2026-12-07 | 1.89 | tafia/calamine |
| petgraph | 0.8.3 | MIT OR Apache-2.0 | 2025-09-30 | 1.64 | petgraph/petgraph |
| fastembed | 7.8.2 | Apache-2.0 | 2026-12-09 | 1.88 | Anush008/fastembed-rs |
| sqlite-vec | 0.1.10-alpha.4 | MIT/Apache-2.0 | 2026-05-18 | — | asg017/sqlite-vec |
| usearch | 2.26.6 | Apache-2.0 | 2026-10-25 | — | unum-cloud/USearch |
| backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 1.85 | Xuanwo/backon |
| oxigraph | 0.5.14 | MIT OR Apache-2.0 | 2026-12-09 | 1.87 | oxigraph/oxigraph |
| fd-lock | 4.0.4 | MIT OR Apache-2.0 | 2025-03-10 | — | yoshuawuyts/fd-lock |
| fs2 | 0.4.3 | MIT/Apache-2.0 | 2018-01-06 | — | danburkert/fs2-rs |
| lol_html | 3.0.3 | BSD-3-Clause | 2026-10-28 | 1.85 | cloudflare/lol-html |
| camino | 1.2.6 | MIT OR Apache-2.0 | 2026-09-15 | 1.61.0 | camino-rs/camino |
| pulldown-cmark | 0.13.6 | MIT | 2026-10-30 | 1.71.1 | raphlinus/pulldown-cmark |
| comrak | 1.4.0 | BSD-2-Clause | 2026-12-09 | 1.89 | kivikakk/comrak |
| scraper | 0.29.0 | ISC | 2026-10-21 | — | rust-scraper/scraper |
| tantivy | 0.27.0 | MIT | 2026-10-17 | 1.88 | quickwit-oss/tantivy |
| stix | 0.3.0 | MIT | 2021-04-16 | — | TedDriggs/cti |
| fs4 | 1.1.1 | MIT OR Apache-2.0 | 2026-12-02 | 1.75.0 | al8n/fs4 |

---

## §3 仓库提交活跃度（G2b，atom feed）

采集命令（无需 token，绕开 api.github.com 未认证 60/h 限流）：

```bash
curl -sL "https://github.com/<owner>/<repo>/commits/<branch>.atom" \
  | grep -oE '<updated>[^<]+' | head -1 | sed 's/<updated>//'
```

> **坑**：owner 必须用 §2 的 `repository` 字段反查。`smol-rs/fd-lock`、`async-rs/async-fs`、`backon-rs/backon` 全是错的 owner，返回空 feed。

| crate | repo@branch | 最新提交 |
|---|---|---|
| text-splitter | benbrandt/text-splitter@main | 2026-12-10T12:10:31Z |
| calamine | tafia/calamine@master | 2026-12-07T23:57:28Z |
| petgraph | petgraph/petgraph@master | **2026-11-14T22:37:41Z** |
| fastembed | Anush008/fastembed-rs@main | 2026-12-09T08:47:00Z |
| sqlite-vec | asg017/sqlite-vec@main | **2026-05-18T06:50:43Z** |
| usearch | unum-cloud/USearch@main | 2026-12-12T01:27:06Z |
| backon | Xuanwo/backon@main | 2026-12-11T14:38:04Z |
| oxigraph | oxigraph/oxigraph@main | 2026-12-12T18:04:47Z |
| fd-lock | yoshuawuyts/fd-lock@master | **2025-04-23T15:00:13Z** |
| fs2 | danburkert/fs2-rs@master | **2018-01-06T22:15:04Z** |
| lol_html | cloudflare/lol-html@main | 2026-11-12T19:26:00Z |
| camino | camino-rs/camino@main | 2026-09-15T03:31:36Z |
| pulldown-cmark | raphlinus/pulldown-cmark@main | 2026-11-30T09:28:08Z |
| comrak | kivikakk/comrak@main | 2026-12-12T01:23:48Z |
| scraper | rust-scraper/scraper@master | 2026-11-16T07:30:50Z |
| tantivy | quickwit-oss/tantivy@main | 2026-12-11T16:44:23Z |
| stix | TedDriggs/cti@master | **2024-01-22T17:17:29Z** |
| fs4 | al8n/fs4@main | 2026-12-02T06:25:30Z |

距基准日 2026-12-13 的越线项（> 2026-06-13 之前）：`sqlite-vec`（209 天）、`fd-lock`（643 天）、`fs2`（约 8 年）、`stix`（发版 2021、提交 2024-01-22）。
`petgraph` 发版越线（439 天）但提交在 29 天前 → 按 G2 分流「G2a ✗ / G2b ✓」。

---

## §4 传递闭包增量（G4 的 vendor 面）

### §4.1 方法

```bash
# scratch 工程：拷 workspace lock + deny.toml，只加一个候选，让 cargo 做最小增量解析
mkdir -p m-<n>/src && printf '[package]\nname="m_<n>"\nversion="0.1.0"\nedition="2021"\nlicense="MIT"\n\n[dependencies]\n<crate> = "..."\n' > m-<n>/Cargo.toml
echo 'fn main(){}' > m-<n>/src/main.rs
cp <repo>/Cargo.lock m-<n>/Cargo.lock
cp <repo>/deny.toml  m-<n>/deny.toml
cargo metadata --format-version 1 >/dev/null    # 18 个候选全部 rc=0
# 再与 workspace Cargo.lock 做 diff：NEW = lock 里多出的 crate，BUMP = 既有 crate 版本被改
```

> **为什么必须拷 workspace 的 `Cargo.lock`**：从零解析会得到与仓库实际解析完全不同的版本集（例：从零解析 `serde` 取 1.0.230，仓库钉的是 1.0.229），算出的 vendor 增量是假的。拷 lock 后 18 个候选 **BUMP 里没有再出现 serde / memchr / smallvec 这类纯版本漂移**，只剩真实的强制跃迁。

### §4.2 结果

| 候选 | `NEW` | `BUMP` | 关键新 crate |
|---|---:|---:|---|
| text-splitter | 9 | 1 | icu_segmenter / icu_segmenter_data / icu_locale_fallback / icu_locale_fallback_data 2.4.0、auto_enums、core_maths、derive_utils、libm（BUMP: itertools 0.14.0→0.15.0） |
| calamine | 19 | 0 | zip 9.9.0、quick-xml 0.42.0、nix 0.32.0、zlib-rs 0.6.9、zopfli 0.8.4、flate2 1.1.11、cfb 0.17.0、codepage 0.1.3、typed-path 0.13.0、atoi_simd 0.18.1、fast-float2 0.2.4、constant_time_eq 0.6.2、core_detect 1.0.0、debug_unsafe 0.1.4、encoding_rs 0.8.44、multiversion_no_op 1.0.0、simd-adler32 0.3.10、zeroize_derive 1.5.0 |
| petgraph | 2 | 2 | fixedbitset 0.5.9（BUMP: foldhash 0.2.0→0.1.5、hashbrown 0.15.5） |
| backon | 1 | 0 | — |
| fd-lock | 1 | 0 | — |
| fs4 | 1 | 2 | —（BUMP: windows-sys 0.101.0、windows-link 0.101.0，仅 Windows 目标） |
| lol_html | 15 | 2 | selectors 0.37.0、cssparser 0.36.0、cssparser-macros 0.6.1、servo_arc 0.4.3、dtoa 1.0.11、dtoa-short 0.3.5、derive_more 2.1.1、phf_macros 0.13.1 …（BUMP: phf_codegen/phf_generator 0.13.1） |
| scraper | 21 | 0 | html5ever 0.40.1、markup5ever 0.40.0、selectors 0.41.0、cssparser 0.38.0、cssparser-macros 0.7.1、ego-tree 0.11.1、string_cache 0.11.0、string_cache_codegen 0.11.2、tendril 0.5.1、web_atoms 0.3.0、phf_macros 0.14.0 … |
| fastembed | 2 | 1 | daachorse 3.0.3（BUMP: **tokenizers 0.21.4→0.23.2**） |
| sqlite-vec | 1 | 0 | — |
| usearch | 15 | 0 | **cxx 1.0.206、cxx-build、cxxbridge-cmd、cxxbridge-flags、cxxbridge-macro、link-cplusplus 1.0.12**、clap 4.6.10 全家、codespan-reporting |
| oxigraph | 21 | 1 | oxrdf/oxrdfio/oxttl/spargebra/spareval/sparopt/oxsdatatypes/oxjsonld/oxrdfxml/oxilangtag/oxiri/sparesults、peg 0.8.6 三件、json-event-parser、dashmap 6.2.1（BUMP: hashbrown 0.14.5） |
| fs2 | 4 | 0 | winapi 0.3.9 + 两个 gnu 变体 |
| camino | 1 | 0 | — |
| pulldown-cmark | 1 | 0 | — |
| comrak（升级） | 0 | 1 | —（BUMP: comrak 1.1.0→1.4.0，仅自身） |
| tantivy | 39 | 3 | tantivy-* 11 个、typetag、ownedbytes、lru 0.18.5、arc-swap、sketches-ddsketch、datasketches、bon 3.10.3 …（BUMP: darling/darling_core/darling_macro 0.20.11→0.24.1） |
| stix | 5 | 11 | petgraph **0.5.1**、fixedbitset 0.2.0、once_self_cell、stix_derive（BUMP: syn 1.0.109/2.0.119→3.0.10、indexmap 2.14.2→1.9.3、uuid 1.29.3→0.8.2、strum 0.28.0→0.20.0 …） |

### §4.3 G4 判据实测（C/C++ 依赖）

```console
$ for d in m-*; do n=$(grep -cE '^name = "(cc|cmake|pkg-config|bindgen|libz-sys|openssl-sys|cxx)"' $d/Cargo.lock); echo "$d: $n"; done
m-backon: 0        m-calamine: 0     m-fd-lock: 0      m-fs4: 0
m-lol_html: 0      m-petgraph: 0     m-scraper: 0      m-text-splitter: 0
m-04-fastembed: 0  m-05-sqlite-vec: 1   m-06-usearch: 2   m-08-oxigraph: 0
m-10-fs2: 0        m-12-camino: 0     m-13-pulldown-cmark: 0
m-14-comrak: 0     m-16-tantivy: 0    m-17-stix: 1
```

命中明细（全部为**不通过 G4** 的候选）：
- `usearch`：`cxx`、`cxx-build`（+ `cxxbridge-*`、`link-cplusplus`）→ 需 C++ 工具链
- `sqlite-vec`：`cc`（编译 C 扩展）→ 需 C 工具链
- `stix`：`cc`（间接，且本身已被 G2 拒）

### §4.4 G5 判据实测（B3 红线：不引 reqwest）

仓库基线本身有 **1** 个 `reqwest`（`grep -c '^name = "reqwest"' Cargo.lock` = 1，来自 `chromiumoxide` 硬传递，不可删）。
判据是**增量**：加了候选之后 `reqwest` 计数不得增加。

```console
$ cd <repo> && grep -c '^name = "reqwest"' Cargo.lock
1
$ for d in /tmp/f4min/m-* /tmp/f4all/m-*; do \
    printf '%s: reqwest=%s\n' "$(basename $d)" "$(grep -c '^name = "reqwest"' $d/Cargo.lock)"; done
```

| 候选 | reqwest 计数 | 增量 |
|---|---|---|
| text-splitter | reqwest=0 | 0 |
| calamine | reqwest=0 | 0 |
| petgraph | reqwest=0 | 0 |
| fastembed | reqwest=0 | 0 |
| sqlite-vec | reqwest=0 | 0 |
| usearch | reqwest=0 | 0 |
| backon | reqwest=0 | 0 |
| oxigraph | reqwest=0 | 0 |
| fd-lock | reqwest=0 | 0 |
| fs2 | reqwest=0 | 0 |
| lol_html | reqwest=0 | 0 |
| camino | reqwest=0 | 0 |
| pulldown-cmark | reqwest=0 | 0 |
| comrak（升级） | reqwest=0 | 0 |
| scraper | reqwest=0 | 0 |
| tantivy | reqwest=0 | 0 |
| stix | reqwest=0 | 0 |
| fs4 | reqwest=0 | 0 |

→ **18/18 增量 0**，无一触碰 B3 红线。

> 注意 `oxigraph`：它提供 `http-client` feature（默认关），**不得开启**——开了会拉 `reqwest`。

### §4.5 MSRV vs workspace 1.99

| 候选 | rust_version | 余量 |
|---|---|---|
| text-splitter | 1.90.0 | ✓ |
| calamine | 1.89 | ✓ |
| petgraph | 1.64 | ✓ |
| fastembed | 1.88 | ✓ |
| usearch | — | ✓ |
| backon | 1.85 | ✓ |
| oxigraph | 1.87 | ✓ |
| lol_html | 1.85 | ✓ |
| camino | 1.61.0 | ✓ |
| pulldown-cmark | 1.71.1 | ✓ |
| comrak 1.4.0 | 1.89 | ✓ |
| tantivy | 1.88 | ✓ |
| fs4 | 1.75.0 | ✓ |

→ **无一因 MSRV 被拒**；G4 的拒因全部来自 C/C++ 依赖。

---

## §5 `cargo deny` 真跑（G1 核心证据）

### §5.1 方法

```bash
cd m-<n> && cargo-deny check licenses   # 用仓库 deny.toml + 仓库 Cargo.lock 增量
cd m-<n> && cargo-deny check advisories
```

### §5.2 licenses（18 条全跑）

| 候选 | exit | 被拒 crate |
|---|---:|---|
| text-splitter | **0** | — |
| calamine | **0** | — |
| petgraph | **0** | — |
| backon | **0** | — |
| fd-lock | **0** | — |
| fs4 | **0** | — |
| **lol_html** | **4** | `cssparser v0.36.0`、`cssparser-macros v0.6.1`、`dtoa-short v0.3.5`、`selectors v0.37.0` |
| **scraper** | **4** | `cssparser v0.38.0`、`cssparser-macros v0.7.1`、`dtoa-short v0.3.5`、`selectors v0.41.0` |
| fastembed | **0** | — |
| sqlite-vec | **0** | — |
| usearch | **0** | — |
| oxigraph | **0** | — |
| fs2 | **0** | — |
| camino | **0** | — |
| pulldown-cmark | **0** | — |
| comrak | **0** | — |
| tantivy | **0** | — |
| stix | **0** | — |

被拒 4 件的许可证全为 **MPL-2.0**，均**不在** `deny.toml` 的 allow 10 项内。
原始报错形态：`error[license-not-encountered]`… 实为 `error: licenses FAILED`，`DENY_EXIT=4`。

> **这是 F3 完全没查的一层**：F3 只取 `versions[0].license`，没算传递闭包。lol_html 自身 BSD-3 合规、scraper 自身 ISC 合规，但闭包里拖进 4 个 MPL-2.0 的 `cssparser` 系 crate。
> 例外说明：`selectors` 在 crates.io 上的当前版本是 0.43.0，但两条候选各自钉的是 0.37.0 / 0.41.0，所以按实际解析版本记。

### §5.3 advisories（18 条全跑）

```console
$ for d in m-*; do cargo-deny check advisories; echo exit=$?; done
# 18 个候选全部 exit=0, errors=0
```

只有 `warning[yanked]`（`pin-project-lite v0.2.17`、`serde v1.0.229`、`serde_core v1.0.229` —— 均来自**仓库既有 lock**，非候选引入）与 `warning[advisory-not-detected]`（对 `deny.toml` 已 ignore 的 4 条 unmaintained：RUSTSEC-2026-0543 chrono / RUSTSEC-2024-0436 paste / RUSTSEC-2024-0449 unsafe-libyaml / RUSTSEC-2025-0057 fxhash）。

→ **18 条候选本身均无 vulnerability**。G1 的失败是纯许可证问题，不是安全问题。

### §5.4 advisory DB 直查（补证候选自身的 unmaintained）

```bash
ls ~/.cargo/advisory-db/crates/<crate>/RUSTSEC-*.md
```

| crate | 条数 | 备注 |
|---|---:|---|
| calamine | 3 | RUSTSEC-2021-0015 / 2026-0436 / 2026-0628 —— 均在 0.40.0 之前修复（`cargo deny` exit 0 已证） |
| pulldown-cmark | 2 | RUSTSEC-2026-0414 / 2026-0433 |
| comrak | 2 | RUSTSEC-2021-0026 / 2021-0063（1.4.0 不受影响） |
| zip / quick-xml | 9 / 2 | calamine 传递；`cargo deny` 实测无命中 |
| rustix | 1 | RUSTSEC-2026-0486（informational=unsound，`patched >= 1.1.6`；workspace 已是 1.1.6） |
| text-splitter / petgraph / backon / fd-lock / fs4 / lol_html / scraper / camino / tantivy / oxigraph / usearch / sqlite-vec / fastembed / stix | **0** | — |

---

## §6 候选 feature 面（G7/G8 输入）

```bash
curl -sL "https://crates.io/api/v1/crates/<c>" | python3 -c "..."   # versions[0].features
```

| crate | feature 集 |
|---|---|
| text-splitter | `code`、`markdown`、`tiktoken-rs`、`tokenizers`、`tokenizers-fancy-regex`、`tokenizers-onig` |
| **calamine** | **`chrono`、`dates`、`default`、`picture` —— 无 `xlsx`、无 `xls`** |
| petgraph | `all`、`default`、`dot_parser`、`generate`、`graphmap`、`matrix_graph`、`quickcheck`、`rayon`、`serde-1`、`stable_graph`、`std`、`unstable` |
| backon | `default`、`embassy-sleep`、`futures-timer-sleep`、`gloo-timers-sleep`、`std`、`std-blocking-sleep`、`tokio-sleep` |
| fd-lock | （无 feature） |
| fs4 | `async-std`、`default`、`fs-err2`、`fs-err2-tokio`、`fs-err3`、`fs-err3-tokio`、`smol`、`sync`、`tokio` |
| lol_html | `_integration_test`、`debug_trace` |
| scraper | `atomic`、`default`、`deterministic`、`errors`、`main`、`serde` |
| fastembed | `accelerate`、`bert-text`、`cuda`、`cudnn`、`default`、`directml`、`fancy-regex`、`hf-hub*`、`image-*`… |
| sqlite-vec | （无 feature） |
| usearch | `default`、`numkong`、`openmp`、`simsimd` |
| oxigraph | `default`、`http-client*`、`js`、`rdf-12`、`rocks` |
| fs2 | （无 feature） |
| camino | `proptest1`、`serde1` |
| pulldown-cmark | `default`、`gen-tests`、`html`、`simd` |
| comrak | `arbitrary`、`attributes`、`bon`、`cli`、`default`、`grid_table`、`phoenix_heex`、`serde`、`shortcodes`、`syntect*` |
| tantivy | `columnar-zstd-compression`、`compare_hash_only`、`default`、`failpoints`、`jitexpr`、`lz4-compression`、`mmap`、`quickwit`、`stemmer`… |
| stix | （无 feature） |

**两条会直接坑到研发的**：
1. `calamine` 写 `features = ["xlsx","xls"]` → `error: failed to select a version for 'calamine' ... does not have that feature`。F3 `06` §2 就是这么写的。
2. `comrak` 升级若漏 `default-features = false` → 拉 `cli`（clap）+ `syntect-onig`（C 依赖 onig）+ `bon`。仓库 `Cargo.toml:133` 已正确写 `default-features = false`。

---

## §7 复现清单（评审者自证用）

```bash
cd <worktree>
python3 docs/architecture-3.0/f4-third-party-gate/verify/f4_intake_check.py    # 文档结构机器检查
cargo-deny check licenses --manifest-path Cargo.toml                            # 仓库当前基线
grep -c '^name = "reqwest"' Cargo.lock                                          # 应为 1
grep -rh '^pub trait ' --include=*.rs crates/ | wc -l                            # 应为 42
ls vendor | wc -l                                                               # 应为 511
```

候选级复现（以 calamine 为例）：

```bash
cd /tmp && rm -rf f4repro && mkdir -p f4repro/src && cd f4repro
printf '[package]\nname="f4repro"\nversion="0.1.0"\nedition="2021"\nlicense="MIT"\n\n[dependencies]\ncalamine = { version = "0.40", default-features = false }\n' > Cargo.toml
echo 'fn main(){}' > src/main.rs
cp <worktree>/Cargo.lock . && cp <worktree>/deny.toml .
cargo metadata --format-version 1 >/dev/null && cargo-deny check licenses; echo "exit=$?"
# 期望 exit=0
```

---

## §8 检查脚本的判别力负控（变异测试）

「检查脚本通过」本身不是证据——只有「**故意写坏能被抓出来**」才是。
对 `verify/f4_intake_check.py` 做了 10 个人工变异，逐个确认脚本由 rc=0 翻成 rc=1，且失败项指到正确检查号。
每个变异跑完立即还原原文，最终工作树与变异前逐字节一致（脚本自身 rc=0 复核）。

| # | 变异内容 | 期望被哪项拦 | 实测 rc | 实测首条失败项 |
|---|---|---|---|---|
| M1 | 00 白名单删掉 `Unicode-DFS-2016` | C3 | **1** | `C3 白名单不一致：00 声明 9 项，deny.toml 实装 10 项；少=['Unicode-DFS-2016']` |
| M2 | F3-DEP-01 的 G4 由 `✓` 改 `✗` | C9 | **1** | `C9 01 结论为依赖但八门非全 ✓：{'G4': '✗', ...}` |
| M3 | F3-DEP-05 拒因门号 `**G2**`→`**G3**` | C11 | **1** | `C11 05 拒因称卡在 G3，但该门标记为 `–`（不是 ✗）` |
| M4 | F3-DEP-02 版本 `0.40.0`→`0.40.9`（02 不改） | C13 | **1** | `C13 02 calamine 版本不一致：01=0.40.9 02=0.40.0` |
| M5 | F3-DEP-04 延后理由里插入 `待研究` | C7 | **1** | `C7 01 出现禁用词 待研究` |
| M6 | F3-DEP-14 延后理由去掉「触发条件/需求驱动/G7」 | C12 | **1** | `C12 14 延后但未写触发条件/需求驱动` |
| M7 | 00 把 `G6` 全部替换成 `GX`（等于删门） | C2（+C18） | **1** | `C2 00 缺少硬门小节 ### G6` |
| M8 | 01 §2 依赖表把 `fs4` 换成 `tantivy` | C16 | **1** | `C16 01 §2 依赖集合 [...] ≠ 主表依赖集合 [...]` |
| M9 | 02 §5.2 把 `lol_html` 的 exit `4` 改成 `0` | C14 | **1** | `C14 11 lol_html G1=✗ 但 02 记录 exit=0` |
| M10 | 主表 `F3-DEP-09`→`F3-DEP-19`（断号） | C5 | **1** | `C5 主表编号异常：缺 ['09'] 多 ['19']` |

**结果：10/10 全部被拦，无一漏网。** 说明 C3/C5/C7/C9/C11/C12/C13/C14/C16/C18 这些检查项不是摆设。

未做变异覆盖的项（并说明原因）：
- C1（文件齐全）：文件不存在时脚本走 `exit 2`，属分支短路，变异等于删文件，无判别力意义。
- C6（列数/门取值）：M2 已间接覆盖门取值合法性；列数错误会让整行解析失败并被 C5/C6 报出。
- C10（拒因为空）：与 C11 同一段代码路径，M3 已覆盖加粗门号缺失分支。
- C17（reqwest 全 0）：`grep` 统计，属数据核对而非规则判断，改动会直接与 §4.4 表冲突。

### §8.1 评审后补的两条负控（M11 / M12）

评审（lead 独立复跑 + 8 条变异）指出两处「能判红但方式不对」，已修并补负控：

| # | 修前缺陷 | 修法 | 变异 | 修后实测 |
|---|---|---|---|---|
| M11 | C7 的禁用词扫描里有 `if "禁止" in ln or "禁用" in ln: continue`，**任何含「禁止」的行整行跳过**——在含「禁止」的行里夹带禁用词不会被抓（真实可绕过洞） | 删掉整行 skip，只靠反引号 / 「」 剥离元讨论（`00` 的禁用词清单本身在反引号内，剥离后无残留） | 在 `01` 末尾追加一行 `禁止伪造证据；该候选的 G6 结论待研究。` | rc=1，`C7 01 出现禁用词 待研究：禁止伪造证据；该候选的 G6 结论待研究。`（修前该行被整行跳过 → rc=0 假绿） |
| M12 | 结论值非法时 `dist[verdict_of(cells)] += 1` 直接 `KeyError: ''` **抛 Python traceback 崩栈**，评审者看到 traceback 会误判「脚本坏了」而非「文档第 N 行结论非法」 | 结论为空串时不计入 `dist`，先由 C7 逐条报门，再由 C8 报「N 行结论不在五值词表内，分布只统计了 M 行」 | 把 `F3-DEP-01` 的结论 `**依赖**` 改成 `**待研究**` | rc=1，无 traceback，输出三条：`C7 01 结论 **待研究** 不在五值词表内` / `C7 01 出现禁用词 待研究` / `C8 1 行结论不在五值词表内，分布只统计了 17 行` |

两条修完基线复跑仍 rc=0（`OK: 18 candidates, 5 依赖 / 3 延后 / 10 拒绝, 8 gates, allow=10 licenses, 0 pending`），变异跑完全部还原原文。

**教训（写进复现清单，评审者也适用）**：凡「跑检查器取证」，先记脚本 `mtime`、跑完再记一次；两次不一致就复跑。否则一次并发改写中途的结果会被当成真结论写进报告（本卡 15:47 曾出现 39 条假 FAIL，即因脚本正被改写）。

### §8.2 验收条件独立判据 `verify/f4_acceptance_check.py`（交叉验证）

`f4_intake_check.py` 是 C1..C18 的**文档自洽**检查器（细粒度，作者自查用）。
为免「同一份解析 bug 同时污染文档和判据」，另写一份**按验收条件原句重新实现**的判据 `verify/f4_acceptance_check.py`：

- `--ac a1`：八门小节齐备（每门「通过判据」+「不通过」）、白名单行反引号集合 **==** `deny.toml` allow、§3 排序分声明「仅同槽位」、§4 流程图覆盖 G1..G8
- `--ac a2`：主表 18 行 × 16 列、编号 F3-DEP-01..18 连续、门取值 ∈ ✓/✗/–、结论 ∈ 五值词表、依赖行八门全 ✓、分布 5/3/10、**01↔02 §2 版本与许可证逐条一致**（升级形态取 `→` 右侧目标版本）
- `--ac a3`：10 条拒绝拒因非空且加粗门号与实测标记一致、3 条延后写触发条件、G1=✗ 的候选在 02 §5.2 有非 0 exit、G4=✗ 的有 C/C++ 证据

两份脚本**互不 import、各写一遍解析**，任一方有 bug 都不会同时骗过两边。基线：`--ac all` → rc=0。

负控（每条跑完立即还原原文，最终 rc=0 复核）：

| # | 变异 | 期望 | 实测 |
|---|---|---|---|
| A1 | 删掉 `### G5` 整节 | a1 红 | rc=1，`硬门小节不齐：期望 G1..G8，实得 ['G1','G2','G3','G4','G6','G7','G8']` |
| A2 | 白名单行删 `ISC` | a1 红 | rc=1，`白名单 ≠ deny.toml：少=['ISC']` |
| A3 | 删主表 `F3-DEP-18` 整行 | a2 红 | rc=1，`主表 17 行 ≠ 18` |
| A4 | 主表 F3-DEP-01 结论 `依赖`→`待研究` | a2 红 | rc=1，`结论 待研究 不在词表` + `分布 4/3/10` |
| A5 | 主表 F3-DEP-01 的 G1 `✓`→`YES` | a2 红 | rc=1，`G1 取值 YES 不在 ✓/✗/–` |
| A6 | F3-DEP-05 拒因门号 `G2`→`G3` | a3 红 | rc=1，`称卡在 G3 但该门标记为 –（不是 ✗）` |
| A7 | 02 §5.2 `lol_html` exit `4`→`0` | a3 红 | rc=1，`G1=✗ 却记 exit=0` |

**7/7 全部被拦。** 与 §8 的 12 条（M1..M12）合计 **19 条负控**，覆盖 a1/a2/a3 三条验收条件各自的核心维度。

### §8.3 评审第二轮（lead 独立复核）暴露的三处假绿 + 修复

lead 在可写副本上对新脚本 `f4_acceptance_check.py` 打了 9 条变异（A1-1..A3-3），9 红 1 绿。逐条追查后确认**两处假绿**，且其中一处**老检查器同样中招**。

#### A1-4：流程图检查被散文救活（新脚本）

```python
s4 = section(std, "§4 判定流程")          # 取整节
miss = [g for g in GATES if g not in s4]  # ← 代码块删了 G7 那行，散文里的 `G7②` 仍命中
```

`§4` 代码块下面有一段散文「…需求驱动（G7②）现在不成立…」。把代码块里 `├─ G7 需求驱动成立？` 整行删掉后，散文里的 `G7②` 让 `"G7" in s4` 仍为真 → 假绿。

修法：只取 `§4` 里**第一个 ` ``` ` 代码块**的正文再判：

```python
m = re.search(r"```[a-zA-Z]*\n(.*?)```", s4, re.S)
flow = m.group(1) if m else ""
miss = [g for g in GATES if g not in flow]
```

实测：变异后 `FAIL a1 §4 流程图未覆盖 ['G7']`，rc=1；老检查器 C18 同一变异也是红（`!! C18 流程图未覆盖：['G7']`）。**这条印证了「两份独立实现只能并列、不能互相替代」** —— 新脚本污染了，老脚本没污染。

顺带在 `00-intake-standard.md` §4 加了一句口径：**流程图的语义正确性由人读，机器只判「八门是否都在图里」**，别把机器判过当成图对了。

#### A1-2：`通过判据` 子串命中 `不通过判据`（两个检查器都中招）

原实现 `if "通过判据" not in blk` —— 但「不**通过判据**」里本身就含「通过判据」。把 G3 的 `| 通过判据 |` 标签改成 `| 过审条件 |` 后：

| 检查器 | 修前实测 | 判定 |
|---|---|---|
| 新脚本 a1 | `OK a1 ... 全部通过` rc=0 | ❌ 假绿 |
| 老检查器 C2 | `OK C2 00 声明 8 道硬门，含通过/不通过判据` rc=0 | ❌ 假绿 |

老 C2 更弱一层：它只在**全文**里各判一次「有通过判据」「有不通过判据」，任意一道门的标签被改名都照样绿。

两处同修：

```python
if not re.search(r"(?<!不)通过判据", blk):   # 负向后顾，排除「不通过判据」
    fail(f"a1 {g} 缺「通过判据」标签")
if not re.search(r"不通过判据|一票否决", blk):
    fail(f"a1 {g} 缺「不通过判据」标签")
```

老 C2 同步改成**逐门**判（`re.search` 取每门小节再判，不再全文判一次）。

实测：变异后新脚本 `FAIL a1 G3 缺「通过判据」标签`、老检查器 `!! C2 G3 缺「通过判据」标签`，双红。

#### G7 原本就缺「通过判据」标签（文档问题，被上面的严格化查出来）

G7 小节只有 `| 形态 | 附加条件 |` 表 + 一行「不通过判据：…」，**没有「通过判据」标签**。检查器改严后立刻红：

```
FAIL a1 G7 缺「通过判据」标签
```

这不是检查器误报 —— a1 要求「每条有明确的通过/不通过判据」，G7 确实只写了不通过侧。补上：

> 通过判据：先定形态（替换自研 / 新增能力 / 升级），再把该形态那一行的附加条件**全部**满足；说不出形态、或形态与证据不符（例如声称「新增能力」却拿不出需求驱动卡号）一律不通过。

#### 9 条变异负控终态（修后重跑）

| # | 变异 | 修前 | 修后 |
|---|---|---|---|
| A1-1 | 删 `### G5` 整节 | 红 | 红 `硬门小节不齐` |
| A1-2 | G3「通过判据」→「过审条件」 | **绿（假）** | 红 `G3 缺「通过判据」标签` |
| A1-3 | 白名单加 `GPL-3.0` | 红 | 红 `多=['GPL-3.0']` |
| A1-4 | 删流程图 G7 行 | **绿（假）** | 红 `§4 流程图未覆盖 ['G7']` |
| A2-1 | 删 F3-DEP-07 行 | 红 | 红 `主表 17 行 ≠ 18` |
| A2-2 | 02 fastembed `7.8.2`→`7.8.1` | 红 | 红 `版本漂移` |
| A3-1 | 08 oxigraph 拒因清空 | 红 | 红 `拒绝但拒因为空` |
| A3-2 | 08 拒因门号 G3→G1 | 红 | 红 `称卡在 G1 但该门标记为 ✓` |
| A3-3 | 04 fastembed 延后删触发条件 | 红 | 红 `延后但未写触发条件` |

**9/9 全红。** 合计负控：§8 的 M1–M12 + §8.2 的 A1–A7 + 本节 A1-1..A3-3 = **28 条**。

#### 教训（写给自己）

1. **子串判断是假绿的第一来源**：`"通过判据" in blk` 会命中「不通过判据」。凡是要判「某标签存在」，先问一句「有没有别的标签把它包住」。
2. **取整节还是取代码块**：`section()` 拿到的是散文+代码块，判结构必须限定在代码块内。散文里的引用会把已删的内容救活。
3. **「全文判一次」等于没判**：C2 原来全文各判一次，八道门里任意一道缺标签都绿。凡「每门/每行都要有」的要求，必须逐门/逐行判。
