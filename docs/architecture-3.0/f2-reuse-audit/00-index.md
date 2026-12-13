# F2 · 自研 vs 成熟组件盘点（REQ-2026-002-02）

- 需求：`REQ-2026-002`《rip-core 现状诊断与成熟组件复用优化》/ 功能点 p2
- 卡片：`t-84e65879` · 分支 `task/REQ-2026-002-02-84e65879` · 基线 `main @ 2518b001`
- 作者：架构师 · 2026-12-13
- 定位：**只读盘点 + 结论**。不写实现代码、不提 PR、不改 `Cargo.toml`、不改 L1/L2 已定契约。

## 0. 一句话结论

按 L0–L3 逐层盘出 **47 个能力项**：

| 结论 | 数量 | L0 | L1 | L2 | L3 |
|---|---|---|---|---|---|
| `已有依赖` | 8 | 4 | 3 | 1 | 0 |
| `保留自研` | 27 | 3 | 8 | 9 | 7 |
| `建议替换` | 4 | 1 | 1 | 2 | 0 |
| `建议参考设计` | 3 | 0 | 1 | 2 | 0 |
| `缺失` | 5 | 0 | 2 | 3 | 0 |
| **合计** | **47** | 8 | 15 | 17 | 7 |

**自研总数 = 34**（`保留自研` 27 + `建议替换` 4 + `建议参考设计` 3）。也就是说：47 项里只有 8 项已由第三方 crate 承载，34 项是本仓自己写的；34 项中真正建议动的只有 4 项，其余 30 项（27 保留 + 3 抄形态）都应当留着。

最值得动手的三条：

1. **`report-engine` 手写 OOXML stored-ZIP 容器**（`crates/report-engine/src/ooxml.rs` 256 行 + `render/docx.rs` 262 行）——这是唯一一处「自己实现 ZIP 规范字节」的地方，且同仓已因 `zip ^8.6.0` 的 6 条 RUSTSEC 而主动放弃 `docx-rs`（`Cargo.toml:126-135` 原文）。结论不是「换 zip crate」（那会重新踩回 advisory 坑），而是**保留自研 + 把边界写成契约**（见 `04-self-built-rationale.md` §3）。
2. **同一仓两套中文分词**：`crates/rtis-search` 用 `jieba-rs =0.7.4`，`crates/search-engine` 用自研 2-gram + `CJK_BRIDGE` 查表。两者不是重复实现，而是**两套不同检索口径**（FTS5 bm25 vs 混合打分），但缺一份「何时用哪套」的书面边界——这是风险项不是替换项。
3. **五个「无原表」注册类型里有三个是空壳**：`connector` 生产实现是 `NoopTransport`，`model_provider` 只有 `ChatProvider` 实现而无注册项，`parser` 无独立 crate。a1 要求「缺哪类要写明尚未实现」，这三类必须如实标注，不能拿 `Kind::parse` 认得出词形就当已实现。

## 1. 文档结构

| 文件 | 内容 | 对应验收 |
|---|---|---|
| `01-inventory.md` | L0–L3 全量盘点表（47 项）：层 / crate / 实现方式 / 结论 / 理由 | a2 |
| `02-registry-kinds.md` | 9 类注册类型逐类落点：owner 表 / authority / 生产写入方 / 是否空壳 | a1 |
| `03-replacements.md` | 4 个「建议替换」项的替换范围（crate + file + 行）+ 对已定契约的影响 | a3 |
| `04-self-built-rationale.md` | 27 个「保留自研」项的判据：为什么换库会改契约 | a2 |
| `05-evidence-log.md` | 取证台账：每条结论背后的可复跑命令与原始输出 | a1–a3 |
| `06-f3-key-alignment.md` | F3 `01-matrix.md` §3 的 9 个 `F2-*` 键 → 本表真实键的对齐（7 个原本对不上）+ `F2-L0-path` 的实测裁决 | a3 |
| `verify/f2_inventory_check.py` | 机器检查器：a1/a2/a3 三条判据的可执行化（C1–C8） | a1–a3 |

## 2. 与既有文档的关系（不制造第二套事实）

`docs/architecture-3.0/10-reuse-candidate-matrix.md` 共 14 行、表体 **10 行**结论（`wc -l` = 14，减标题、空行、表头、分隔行）。本卡**不替换它**，而是把它作为子集扩写：

- 这 10 行在本盘点里逐行保留原结论（`Retain` → `保留自研`，`Extend, do not replace` → `保留自研`）。
- 唯一需要澄清的是 **`Graph database | PostgreSQL relational/recursive queries | Do not add before load proof`**：本卡不提出任何图数据库候选，`knowledge_graph` 的实体/关系写入面判 `保留自研`，与「不引入图数据库」口径一致。
- 结论：**0 条修订**。

与 F3 的分工：F3 回答「同类项目/生态里有什么」，本卡回答「本仓每一项现在是自研还是依赖、要不要换」。

> **更正（第二次修订，推翻了第一次修订的结论）**：第一次修订曾断言「`F3-DEP-xx` 是伪编号、F3 没有任何依赖候选清单」。**这个断言是错的，现已撤回。**
>
> 错因：F2 与 F3 是**并行 worktree**，各自跑在独立分支上。我只在自己分支（`task/REQ-2026-002-02-84e65879`）里 `ls docs/architecture-3.0/` 与 `grep -rn "F3-DEP" docs/`，看到只有 `audit-f3/`（`proposal-A-registry-plane.md`、`proposal-B-files-first.md`、两份 baseline json、`verify/`），就断定 F3 无候选清单。实际 F3 的产物在自己的分支上：
>
> ```bash
> git worktree list | grep REQ-2026-002-03
> # /media/emo/code/pensting/rip-core/.agents/worktrees/REQ-2026-002-03-3ee1eaf6  58910f1d
> ls /media/emo/code/pensting/rip-core/.agents/worktrees/REQ-2026-002-03-3ee1eaf6/docs/architecture-3.0/f3-benchmark/
> # 00-index.md 01-matrix.md 02-cognee.md 03-onyx.md 04-dify.md 05-ragflow.md
> # 06-ecosystem-candidates.md 07-boundary-rules.md 08-evidence-log.md verify
> ```
>
> `06-ecosystem-candidates.md` 里 `F3-DEP-01` … `F3-DEP-18` 全部真实存在。**教训：跨卡引用核实必须跨 worktree，只看自己分支会把并行的真实产物误判成伪造。**
>
> 本卡与 F3 的实质关系（诚实记录）：F3 判 `F3-DEP-03 petgraph` 与 `F3-DEP-07 backon` 为「**依赖**」，而本卡对同一两项判「倾向保留 / 倾向不实施」。两处分歧在 `03-replacements.md` §2.2、§2.3 已各有技术理由，并且 F3 对这两项的落点引用失准（详见 §2.2 与 §2.3 的「与 F3 裁决的差异」小节）。本卡不因 F3 判「依赖」就改判——分歧保留并写明，交 F4 打分裁决。

## 3. 结论词表（封闭五值）

| 值 | 含义 | 对代码的影响 |
|---|---|---|
| `已有依赖` | 该能力已由 workspace 内某个第三方 crate 承载 | 零 |
| `保留自研` | 自研实现承载领域语义，换库会改已定契约或丢失语义 | 零 |
| `建议替换` | 自研通用能力可用成熟库同签名替换，收益 > 迁移成本 | 改 `Cargo.toml` + 改实现，需过 F4 打分 |
| `建议参考设计` | 只抄契约形态，不引一行代码 | 零（文档与自研实现参考） |
| `缺失` | 该能力在本仓不存在或只有空壳 | 需新建，不在本卡范围 |

检查器拒收其他写法（不接受 `待研究` / `TBD` / `视情况`）。

## 4. 三条硬边界（本卡自己遵守）

1. **不写实现代码**：本卡只产出文档与检查器脚本；4 个「建议替换」项全部标注为「交 F4 复核后由后续卡实施」。
2. **不改已定契约**：全仓 `crates/` 下 42 个 `pub trait`（`grep -rn "pub trait " --include=*.rs crates/ \| grep -v /tests/ \| wc -l`）签名一处不动。4 个替换项全部落在「同签名替换」形态（见 `03-replacements.md` §2）。
3. **不引 reqwest**：`crates/wsw-runtime/Cargo.toml` 与 `crates/wsw-message/Cargo.toml` 的红线优先于任何候选评估；本卡没有提出任何 HTTP 客户端类候选。

## 5. 机器检查结果

见 `verify/f2_inventory_check.py`（C1–C8），运行方式与实测输出记录在 `05-evidence-log.md` §6。

```
$ python3 verify/f2_inventory_check.py
[PASS] C1  9/9 类全部出现
[PASS] C2  47 行结论值全部合法
[PASS] C3  47 行 × 6 列；分层 {'L0': 8, 'L1': 15, 'L2': 17, 'L3': 7}
[PASS] C4  4/4 项在 03 有 crate + file + 行
[PASS] C5  27/27 项在 04 有判据
[PASS] C7  18 个 F3-DEP 编号可解析，引用全部有效
[PASS] C8  9 个 F3 键全部对齐；映射到本表 13 个真实键 + 1 个无对应项
[PASS] C6  38 处 file:line 引用全部有效

8/8 passed
```
