# 05 · RAGFlow（infiniflow/ragflow，**Go**）

- 采集：2026-12-13，GitHub 目录列表 API + `raw.githubusercontent.com` 单文件取原文
- 语言/形态：**已从 Python 重构为 Go**；容器化部署（含 Elasticsearch/Infinity 等外部引擎）
- 结论先行：**不可整块复用**（Go 运行时 + 多引擎绑定）；可照搬一处**接口形态**：**存储后端可插拔接口 + 后端能力差异用参数显式化**。这条与本仓 `crates/unified-search` 的双通道设计方向一致，可作为「未来接第三个存储后端」的模板。

## 1. 重要前提：语言已变

需求原文把 RAGFlow 列为「Python/容器化架构」之一（`req-dbebd3` 风险条目 4）。**实测不成立**：`infiniflow/ragflow` 的 `main` 分支已是 **Go 工程**，目录结构为 `internal/` + `cmd/` 风格，`internal/` 下 35 个包。

这一点要写进报告：**对标结论的形态变了，但结论没变**——Go 的接口与 Rust trait 更接近（都是静态派发 + 显式实现），所以它的接口范式比 Python 项目**更可借鉴**；但整块复用仍然不成立（运行时不同、外部引擎绑定深）。

另：`internal/deepdoc/parser/pdf_parser.go`、`internal/parser/chunk.go` 在 main 分支 **404**（路径已重构）。因此解析/分块两层**只作方向记录，不作证据**——这是取证纪律，避免把「目录名」当「实现细节」。

## 2. 能力路径

| 层 | 路径 | 观察 |
|---|---|---|
| 存储引擎契约 | `internal/engine/engine.go` | 见 §3（**核心可借鉴项**） |
| 存储后端 | `internal/engine/{elasticsearch,opensearch,infinity,oceanbase,seekdb,serenedb,opengauss,vastbase}/` | 8 个后端各自实现 |
| 引擎辅助 | `internal/engine/probe.go` / `walk.go` | 后端探活与遍历 |
| 文档解析 | `internal/deepdoc/`（`native` + `parser/{image,office,pdf}`） | 目录已重构，具体文件 404 |
| 解析流水线 | `internal/parser/` | 同上 |
| 检索 | `internal/rag/` / `internal/retrieval/` / `internal/agentic_rag/` | |
| 权限 | `internal/permission/` | 租户级 |
| 同步 | `internal/syncer/` | 外部源同步 |
| 存储抽象 | `internal/storage/` | 对象存储 |
| 其他 | `admin` `agent` `binding` `channels` `cli` `common` `compliance` `dao` `desktop` `entity` `handler` `harness` `ingestion` `license` `mcp` `migration` `observability` `router` `server` `service` `testutil` `tokenizer` `utility` `webui` | |

## 3. 可借鉴点 A：双接口 + 能力差异参数化（**核心**）

`internal/engine/engine.go` 原文符号：

```go
type EngineType string
// 八值：elasticsearch / opensearch / infinity / oceanbase /
//       seekdb / serenedb / opengauss / vastbase

type DocEngine interface {
    // 分块存储
    CreateChunkStore(ctx, baseName, datasetID, vectorSize, parserID, language)
    InsertChunks(ctx, chunks, baseName, datasetID, language)
    UpdateChunks(...)
    DeleteChunks(...)
    Search(ctx, *types.SearchRequest)
    GetChunk(...)
    DropChunkStore(...)
    ChunkStoreExists(...)
    // 元数据存储
    CreateMetadataStore(ctx, tenantID)
    InsertMetadata(...)
    UpdateMetadata(...)
    DeleteMetadata(...)
    DeleteMetadataKeys(...)
    DropMetadataStore(...)
    MetadataStoreExists(...)
    SearchMetadata(ctx, *types.SearchMetadataRequest)
}
```

**三处关键设计**：

1. **分块存储与元数据存储是两套并行方法组**，不是一套。理由：向量库擅长存向量+文本，元数据（租户、数据集、权限）往往要另一套索引。
2. **后端能力差异用参数显式化，不用分支判断**。注释解释 `language` 参数：
   > 「the dataset language, needed by engines whose fulltext analyzer is fixed when the index is created; the others ignore it」
   → 不支持的引擎**忽略**该参数，而不是 `if backend == "es" {...}`。
3. `EngineType` 是 `string` 的具名类型 + 八个常量，**后端选择是配置项不是代码分支**。

**本仓现状**（`crates/unified-search/src`）：

- `:276 fn rrf_merge(`
- `:281 let k = 60.0_f32;`
- `:472 let merged = rrf_merge(pg_hits, sqlite_hits, input.limit);`
- SQLite 面失败降级为空通道，注释「检索是只读派生」

→ **双通道写死在函数签名里**（`pg_hits` / `sqlite_hits` 两个具名参数）。加第三个后端（如未来的向量专用库）必须改 `rrf_merge` 签名与全部调用点。

**落地形态（只借鉴形态，不动现有签名）**：

1. 把通道抽象成 `trait SearchChannel { fn name(&self) -> &'static str; fn search(&self, q: &Query) -> Result<Vec<Hit>, ChannelError>; }`，`rrf_merge` 新增一个**泛型重载** `rrf_merge_channels(&[&dyn SearchChannel], k, limit)`，保留原 `rrf_merge(pg, sqlite, limit)` 不动（老调用点零改动）。
2. 通道能力差异走 `ChannelCaps { supports_vector: bool, supports_fulltext: bool, fixed_analyzer_at_create: bool }`，调用方读 caps 决定要不要传 `language` 类参数，**不在融合层写 if**。
3. 降级语义沿用现状（失败通道 → 空通道 + 记录），不改成错误。

## 4. 可借鉴点 B：引擎探活与遍历分离

`internal/engine/probe.go` / `walk.go` 单独成文件——探活（能否连）与遍历（能否列全）是两个正交能力，不与 `DocEngine` 的业务方法混在一起。

**本仓对位**：`crates/tool-registry/src/health.rs` 已有健康检查概念；`crates/unified-search` 的通道健康未独立。判为 `借鉴`，不排期（无需求驱动）。

## 5. 明确不借鉴

| 项 | 理由 |
|---|---|
| Go 运行时 | 与本仓 Rust Core 范式冲突 |
| 8 个外部存储引擎的绑定 | 本仓 `10-reuse-candidate-matrix.md` 已定「Mixed retrieval → Extend, do not replace」，不新增存储后端 |
| `internal/deepdoc/` 的解析实现 | 文件已 404，无证据；且本仓解析走 `document-router` 六通道（容器化工具），层级不同 |
| `internal/license/` | 商业授权模块，与本仓无关 |
| `internal/webui/` | 非本卡范围 |
| `internal/agentic_rag/` | 本仓 `agent-engine` 已有规划循环，重复 |

## 6. 版本与许可

- 仓库：`infiniflow/ragflow`，Apache-2.0。
- 未锁定 commit；引用只对 2026-12-13 默认分支成立。
- **取证备注**：本文所有 Go 符号均来自 `raw.githubusercontent.com` 取到的实际文件内容；目录名（如 `deepdoc/parser/`）不作为实现细节证据。
