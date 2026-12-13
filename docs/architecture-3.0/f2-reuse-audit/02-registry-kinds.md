# F2 · 九类注册类型逐类落点（a1）

a1 原话：*"统计本仓九类注册类型（Tool / Plugin / Skill / Workflow / MCP Gateway / Connector / Parser / Model Provider / Evaluator）的 owner 表、authority、生产写入方，明确哪些类尚未实现"*。

## 0. 判据来源

九类的权威定义在 `migrations/035_registry_entry.sql` 的 CHECK 约束与 `crates/registry-plane/src/model.rs` 的 `KINDS: [&str; 9]`（`:74-84`）。两处词表**逐字一致**（`model.rs:112-121 as_str()` 与 SQL CHECK 对得上），这是本卡判定的唯一依据。

`authority` 二分由 `migrations/035_registry_entry.sql:10-17` 定义：

- `'registry_entry'`：该类在仓里**没有自己的表**，`registry_entry` 是唯一事实源。
- `'external'`：该类**已有原表**，`registry_entry` 只存注册元数据 + locator，业务字段（name/description/schema/provenance…）仍只在原表，**禁止复制进来**；一致性由 `rp-registry reconcile` 校验。

`crates/registry-plane/src/lib.rs:1-13` 头注把这条写成了边界纪律：「本 crate 是注册面不是执行面」「不是第二套事实体系」。

## 1. 九类总表

| # | kind | authority | owner 表 | 生产写入方（实测） | 实现体量 | 结论 |
|---|---|---|---|---|---|---|
| 1 | `tool` | `external` | `tool` / `tool_version`（`migrations/001_init.sql`） | `crates/agent-engine/src/{evidence.rs:207, memory/evidence.rs:401, memory/research.rs:465, trace.rs:630}` | `tool-registry` 3548 + `tool-engine` 17312 行 | 已实现 |
| 2 | `plugin` | `external` | `plugin`（`migrations/009_plugin.sql`） | `crates/plugin-registry`（`source/mod.rs:80 Source` 五类来源） | `plugin-registry` 4471 + `plugin-runtime` 12254 + `plugin-orchestrator` 1721 行 | 已实现 |
| 3 | `skill` | `external` | `skill`（`migrations/001_init.sql:322`） | **无 Rust 写入方**（`grep "INSERT INTO skill" crates/` 空） | `rtis-kit/src/skill.rs` 249 行（只读 125 个 `.md`） | **部分实现：只读无写** |
| 4 | `workflow` | `external` | `workflow` / `workflow_definition`（`migrations/003_tools_workflow.sql:40`） | `crates/workflow-engine/src/store.rs:177` 与 `:471`（`INSERT INTO workflow_definition`） | `workflow-engine` 10009 行 | 已实现 |
| 5 | `mcp_gateway` | `registry_entry` | 无（本表即事实源） | **注册项无生产写入**（`grep "McpGateway\|mcp_gateway" crates/mcp-server/src/ crates/tool-registry/src/` 空） | 协议面 `mcp-server` 5341 行（`rmcp = "=3.10.0"`） | **协议面已实现，注册项未接线** |
| 6 | `connector` | `registry_entry` | 无 | **空壳**：`crates/registry-plane/src/connector/` 只有 `mod.rs`，`ConnectorTransport`（`:276`）唯一实现是 `NoopTransport`（`:285-287`） | 单文件 | **未实现（假实现）** |
| 7 | `parser` | `registry_entry` | 无 | 解析端口在 `knowledge-orchestrator/src/parser.rs`（`DocumentParser:167` / `OCRProvider:173`，Podman+Host 双实现）；`document-router` 是通道编排 | `document-router` 3574 + 解析端口在 `knowledge-orchestrator` | **端口已实现，无独立 parser 注册项** |
| 8 | `model_provider` | `registry_entry` | 无 | **注册项无实现**（`grep ModelProvider crates/ \| grep -v registry-plane` 空）；客户端走 `agent-engine/src/llm_planner.rs:39 ChatProvider` + `async-openai = "=0.43.0"` | 单 trait + 客户端 | **未实现（靠配置，不靠注册面）** |
| 9 | `evaluator` | `registry_entry` | 无 | `crates/research-engine/src/capabilities/evaluator.rs`（437 行，六项结构检查 + 三项显式未评估） | 437 行 | **已实现（但不 impl L1 `Evaluation` trait）** |

## 2. a1 要求的「尚未实现」清单（4 条，逐条给证据）

### 2.1 `connector` —— 空壳

```
$ ls crates/registry-plane/src/connector/
mod.rs
$ grep -n "NoopTransport" crates/registry-plane/src/connector/mod.rs
14://! 一个 [`NoopTransport`]，让契约测试与 a5 的 round-trip 断言可执行。
285:pub struct NoopTransport;
287:impl ConnectorTransport for NoopTransport {
```

头注 `:14` 自己写明用途是「让契约测试与 a5 的 round-trip 断言可执行」。测试 `:425` 断言 `NoopTransport.execute(&e)` 回 `correlation.trace_id`。生产路径无任何真实传输实现。

**判定**：按 a1 要求如实标注为「尚未实现」。`10-reuse-candidate-matrix.md` 无对应行（其表体只有 10 行，且内容是平台核心能力复用，不含注册项级别的明细），因此不涉及修订。

### 2.2 `model_provider` —— 注册项无实现

```
$ grep -rn "ModelProvider" --include=*.rs crates/ | grep -v registry-plane
（空）
```

`model.rs:102` 的 doc 注释声称 `owner_crate=agent-engine`，但 agent-engine 内没有任何 `ModelProvider` 类型或注册调用。模型清单完全由配置（base URL + 环境变量）决定，注册面拿不到「有哪些模型供应商」。

**判定**：「尚未实现」。注册面里这一类的行只能由人手工 `rp-registry register` 写入，没有代码路径产生。

### 2.3 `mcp_gateway` —— 协议面有、注册项无

```
$ grep -rn "McpGateway\|mcp_gateway" --include=*.rs crates/mcp-server/src/ crates/tool-registry/src/
（空）
```

`crates/mcp-server` 是完整 MCP 服务端（5341 行，`rmcp = "=3.10.0"`，`server`+`transport-io` 最小 feature），但它是**被调用的协议面**，不是「网关注册项的 owner」。没有任何代码把「这个 MCP 网关」写进 `registry_entry`。

**判定**：「协议面已实现，注册项未接线」。这一条与 2.2 的区别是：模型供应商连协议面都要靠外部 SDK，MCP 网关的协议面是本仓自研且完整。

### 2.4 `skill` —— 只读无写

```
$ grep -rn "INSERT INTO skill" --include=*.rs crates/
（空）
```

`crates/rtis-kit/src/skill.rs`（249 行）只做「读 125 个 `<name>.md` 的 YAML front-matter → 列表」。`skill` 表（`migrations/001_init.sql:322`）在 Rust 侧只有 SELECT，写入靠 ETL/迁移脚本。

**判定**：「部分实现」。它不是空壳（读取与解析是真实现），但注册面意义上的「注册动作」没有代码路径。

## 3. 三条与 `authority` 语义相关的实测约束

### 3.1 `authority='external'` 的四类不能有业务字段副本

`migrations/035_registry_entry.sql:43` 要求 `contract_ref TEXT NOT NULL CHECK (length(contract_ref) BETWEEN 1 AND 512)`，且 `:17` 写「`authority='external'` 的行必须有 contract_ref 指向其在原表的定位键」。

这解释了为什么 `01-inventory.md` 里 `tool`/`plugin`/`skill`/`workflow` 四类的「实现体量」列都是几万行——它们的主体在原表 + owner crate，注册面只是一层元数据。

### 3.2 五类无原表的 `owner_crate` 声明与实际实现体量不匹配

`model.rs` 的 doc 注释声明：

| kind | 声明的 owner_crate | 该 crate 内该能力的实际实现 |
|---|---|---|
| `mcp_gateway` | （未声明） | `mcp-server` 5341 行（协议面） |
| `connector` | （未声明） | `registry-plane/connector/mod.rs` 的 `NoopTransport` |
| `parser` | `document-router` | 解析端口实际在 `knowledge-orchestrator` |
| `model_provider` | `agent-engine` | 无 |
| `evaluator` | `research-engine` | `capabilities/evaluator.rs` 437 行 ✓ |

5 条里只有 `evaluator` 的声明与实际一致。`parser` 的声明**指向了编排层而非解析层**——真正的 `DocumentParser`/`OCRProvider` 端口在 `knowledge-orchestrator/src/parser.rs`。这不是缺陷（`document-router` 确实是 parser 这个 kind 的业务归属），但会让「按 owner_crate 找实现」的人走错 crate。转 F5 登记。

### 3.3 `035_registry_entry.sql` 头注与文件实际位置矛盾

```
$ head -1 migrations/035_registry_entry.sql
-- 035_registry_entry.sql —— L2 Capability Plane 统一注册项（F3 提案稿，未入 migrations/）
$ ls migrations/035_registry_entry.sql
migrations/035_registry_entry.sql
```

头注说「未入 migrations/」，但它**已经在 `migrations/` 里**，且 `migrations/` 编号连续无缺（001–045，`ls migrations/*.sql | cut -c1-3` 逐个核对）。这是 F3 方案定稿后未回头改头注留下的漂移，不影响功能（`crates/database/src/migrate.rs` 只按文件名版本号执行），但会误导读者以为 035 还没落。

**判定**：文档漂移，转 F5 登记，本卡不改（改头注是另一张卡的事）。

## 4. 与 a1 判据的对照

| a1 要求 | 本节落点 | 是否满足 |
|---|---|---|
| 九类全部列出 | §1 总表 9 行 | ✓ |
| 每类的 owner 表 | §1「owner 表」列（4 类给具体迁移文件+行，5 类明确「无」） | ✓ |
| 每类的 authority | §1「authority」列（4 `external` + 5 `registry_entry`） | ✓ |
| 每类的生产写入方 | §1「生产写入方」列，全部带 `file:line` 或明确的 grep 空结果 | ✓ |
| 明确哪些尚未实现 | §2 四条（connector / model_provider / mcp_gateway / skill），逐条给可复跑命令 | ✓ |
