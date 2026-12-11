# E7 契约面依赖审计（DB / Domain / Kernel 解耦）

- 日期：2026-12-11
- 批次：`docs/RIP-CORE-REMAINING-TASKS-EXECUTION-PLAN.md` §10.1 第 1–2 项、§10.2 第 1 项
- 性质：只读审计 + 一条可执行回归（`scripts/tests/test_public_api_snapshot.py::test_no_contract_crate_depends_on_database`），未改任何生产代码

## 结论

| 验收项 | 结果 | 证据 |
| --- | --- | --- |
| Kernel contract 依赖树不含具体数据库 driver | 通过 | 三个契约 crate 的 `src/` 中 `rusqlite` / `database::` / `postgres` / `sqlx` 命中 0；`cargo check --workspace --all-targets` 通过 |
| 不含应用 crate | 通过 | `arch_dep_check.py` 的 `contract=29` 边全部是 L1/L0 → L1，无上行引擎依赖 |
| 不含 Domain **实现** | 部分：存在共享词表/ID newtype 依赖 | `knowledge-contracts` 两处 `use domain::…`，见下 |
| 每张受管表单一写入 owner | 未在本批验证（`f2_contract_check.py ownership` 只证明 26 张知识表**有**归属声明） | 见「未覆盖」 |

## 逐项发现

### 1. 数据库类型：干净

```bash
$ grep -rn "rusqlite\|database::\|postgres\|sqlx" crates/knowledge-contracts/src crates/runner-contracts/src crates/report-contract/src
crates/knowledge-contracts/src/error.rs:5://! 消息，不向上层泄漏 `postgres::Error` / `rusqlite::Error` 等具体类型。
```

唯一命中是一行文档注释，声明「不向上层泄漏 driver 类型」；`ContractError` 是 `{ module, reason }` 纯 std 结构。`report-contract` 与 `runner-contracts` 零命中。

### 2. Domain 依赖：两处，均为词表/ID，不是实体实现

| 文件:行 | 导入 | 判定 |
| --- | --- | --- |
| `crates/knowledge-contracts/src/knowledge_store_v2.rs:8` | `domain::kcard::{EvidenceLevel, KnowledgeCardId, KnowledgeType, ReviewStatus, RiskFlag, SourceTrust, VerificationStatus}` | 2 个 ID newtype + 5 个封闭词表枚举；无字段级实体结构、无行为实现 |
| `crates/knowledge-contracts/src/ingestion_v2.rs:6` | `domain::ids::{RunId, TraceId}` | ID newtype |

这两条边已被 `arch_dep_check.py` 记为 `contract` 边（同层/契约边 29 条全部签约），不是基线豁免。判断依据：契约 trait 的方法签名需要与实现侧**同一套**词表和 ID 类型，否则每个 engine 都要在边界上做一次无损转换，转换本身才是真正的耦合点。把它们复制进 contracts 会制造第二套词表，必须配 parity 测试，收益小于成本。

若后续要彻底消除：把 `domain::kcard` 的 7 个词表项提升为 `knowledge-contracts::vocab`，`domain::kcard` 改为 `pub use` 转发，再删契约侧对 `domain` 的依赖。这是一次跨 3 个 crate 的重命名级重构，需要独立批次，不在本轮做。

### 3. 依赖方向

```bash
$ python3 scripts/arch_dep_check.py
same-layer=26  contract=29  baseline=0
rule-violations=0  carried=0  new=0  stale-baseline=0  stale-contract=0
OK  依赖方向检查通过：无新增违规、无基线漂移、同层边全部签约
```

`contract=29` 表示 29 条边被显式登记为契约边（含 `knowledge-contracts → domain`），没有一条走 `baseline` 豁免。

### 4. 回归防线

`scripts/tests/test_public_api_snapshot.py::InventoryTest::test_no_contract_crate_depends_on_database` 在 CI 里断言：所有 `*-contracts` 与 `report-contract` 的运行时空依赖不含 `database`、`rusqlite`。任何人给契约 crate 加数据库依赖会直接红，不需要等架构评审。

```bash
$ python3 scripts/tests/test_public_api_snapshot.py -k no_contract 2>&1 | tail -3
test_no_contract_crate_depends_on_database ... ok
```

## 未覆盖（诚实标注）

- **单一写入 owner 的运行期证明**：`f2_contract_check.py ownership` 只证明 26 张知识表在声明文件里有归属，不证明「只有一个组件能写」。真正的证明需要逐表审计 `INSERT/UPDATE/DELETE` 调用点（跨 37 个 crate），本轮未做。
- **workspace scope 负控**：E7.2 要求的跨 workspace 读写拒绝测试（KnowledgeStore / Ingestion / Context / Plugin Store / Runner Artifact / Retrieval）尚未补齐；本轮仅在 `tool_run_progress` 上用 run scope 外键 + Engine 侧 RUNNING 判定覆盖了 Runner 进度这一条。
- **迁移的失败回滚测试**：037 是 additive `CREATE TABLE IF NOT EXISTS`，没有回滚脚本；database crate 的 `backup_restore` 与 `p0_*` 迁移链测试覆盖了「重复执行幂等」与「链尾版本」，但未覆盖「中途失败后 user_version 与 schema 一致性」。

以上三项是 E7 剩余的主体工作量，下一批按 `KnowledgeStore → Ingestion → Context → Plugin Store → Runner Artifact → Retrieval` 的顺序逐个补负控。
