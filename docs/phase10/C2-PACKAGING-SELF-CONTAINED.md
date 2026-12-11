# C2：包资源完整性与「解包后自足」

> 判据一句话：**把一个 crate 需要的所有目录离开仓库，它还能不能 `cargo build`。**
> 「在仓库里能编过」不算证据——别的 member 会顺手把缺的东西补上，或者 workspace
> 继承把版本号补上。

## 两套判据，覆盖两类 crate

| 类别 | 数量 | 为什么需要另一套 | 脚本 |
| --- | --- | --- | --- |
| `exclude` 出 workspace 的独立包 | 4 | 自带 `version` 与依赖表，单拷目录即可构建 | [`scripts/check_crate_standalone.sh`](../scripts/check_crate_standalone.sh) |
| workspace member | 41（含上面的 4 个在闭包里被顺带带入） | `version.workspace = true` / `dep = { workspace = true }` 全指向根清单，单拷目录**连版本号都读不出来** | [`scripts/check_workspace_crates_standalone.sh`](../scripts/check_workspace_crates_standalone.sh) |

第二套的做法：取一个 crate 的 **path 依赖闭包**（递归所有 workspace 内部依赖 →
`crates/<name>` 全集），整组拷到临时目录，**合成一个只含这批 crate 的 workspace 根清单**
（抄根 `[workspace.package]` 与闭包内用到的 `[workspace.dependencies]`，`path` 依赖改写成
相对目录），带 `Cargo.lock` + `vendor/` 软链 + `.cargo/config.toml`（`vendored-sources`），
然后 `cargo build --offline --workspace`。

## 三种失效必须分清

| 现象 | 是「包不自足」吗 | 处置 |
| --- | --- | --- |
| `--offline` 报去下载 `.crate` | **不是**，是分发方式缺依赖来源 | 软链 `vendor/` + vendored-sources |
| `include_str!` 指到包外文件缺失 | **是**，包依赖了仓库别处的真源 | 补进来并在报告里列出清单（见下） |
| `embed_migrations!("../../migrations_pg")` 目录缺失 | **是**，同上是包外真源 | 整目录拷贝并列出 |

第三种是 refinery 的 proc macro：目录不在，宏在编译期 panic（`error: proc macro panicked`），
报错点落在 `crates/intel-db/src/lib.rs:140`，看代码完全看不出是资源问题。

## 包外真源清单（30 项，实测）

`scripts/lib_collect_external_resources.py` 扫 `include_str!` / `include_bytes!` /
`embed_migrations!`，把**落在 crate 目录之外**的引用还原成仓库相对路径：

| 来源 | 条目 |
| --- | --- |
| `schemas/sarif/` | `sarif-schema-2.1.0.json`（report-engine） |
| `schemas/document-ir/` | `ir-v1.schema.json`（intel-db） |
| `schemas/plugin-manifest/` | `v1.json`（plugin-registry） |
| `schemas/research-capability/` | 14 份 request/result schema（research-engine，`concat!(env!("CARGO_MANIFEST_DIR"), …)` 形态） |
| `schemas/verification/` | 5 份（verification-engine） |
| `schemas/workflow/` | `definition-v1.schema.json`（workflow-engine） |
| `manifests/tools/` | `rip.knowledge.stix.decode.json`、`rip.knowledge.stix.interop.json`（plugin-orchestrator） |
| `manifests/plugins/` | `knowledge.attack-stix.json`（plugin-orchestrator） |
| `migrations/` | `030_wsw_ws_frame.sql`（wsw-runtime） |
| `migrations_pg/` | 整目录（intel-db，refinery `embed_migrations!`） |

这是**既有设计**：编译期内嵌保证运行期零路径依赖、离线可构建。本批不改这个设计，
只是把它**量出来并显式补齐**，让「解包后自足」这件事从「感觉可以」变成可判定的绿灯。
真要消除，得把资源挪进各自包内或改用 `cargo package` 的分发形态——属发布形态决策。

## 跑法与预期

```bash
# 默认样本组（12 个 crate，PR 里跑这一档）
bash scripts/check_workspace_crates_standalone.sh
# → [PASS] workspace 闭包解包后独立构建；== 汇总: PASS=1 FAIL=0

# 全量（41 个 crate 闭包，约 10+ 分钟，留给 nightly）
bash scripts/check_workspace_crates_standalone.sh --all
# → members: 41；PASS=1 FAIL=0

# 负控：故意不补包外资源，必须红
bash scripts/check_workspace_crates_standalone.sh --only report-engine --no-external
# → error: couldn't read .../schemas/sarif/sarif-schema-2.1.0.json；FAIL=1
```

缓存落在 `target/ws-standalone`（与主 workspace 的 `target/` 分开，避免互相污染）。
临时目录在 `trap` 里清理，不需要手工收拾。

## CI 位置

`.github/workflows/ci.yml` 的 `Rust workspace（测试与 clippy 零警告）` job，紧跟
`独立包解包构建` 之后。默认样本组而不是 `--all`：PR 反馈时间优先，全量闭包属夜间事。
