# F5 优化与改造清单 · 索引

- 卡片：`t-28642e1c` / `REQ-2026-002-05` / 功能点 `p5`
- 角色：架构师（方案棒）
- 状态：**v2 已定案**（非作者评审 lead 通过，`design.status=approved`，定案稿 `d1`）；卡在「待开发」，下一棒是研发按 `04-card-plan.md` 开卡实施
- 上游：F1 `docs/architecture-3.0/audit-f1/` · F2 `docs/architecture-3.0/f2-reuse-audit/` · F3 `docs/architecture-3.0/f3-benchmark/` · F4 `docs/architecture-3.0/f4-third-party-gate/`
- 下游：F6（不倒退前置校验与交付，`t-aebaad6e`）以本清单为输入

## 这份文档解决什么

F1 判了 9 条缺陷、F2 判了 47 项复用与 4 条替换建议、F3 判了 18 条候选、F4 判了 18 条引入裁定。
这些结论**已经足够**，缺的是把它们收敛成「谁来做、做什么、做到什么算完」的可开卡清单。
F5 不重新评估任何上游结论，只做三件事：

1. **一一对位**：每一条上游结论在清单里有且只有一个落点（`01-backlog.md`）。
2. **判据可跑**：每条的验收判据写成一条能执行的命令或一条明确的新增判据（`03-gate-impact.md`）。
3. **开卡归属**：每一条写明是「新开需求」还是「并入既有卡」，并给出理由（`04-card-plan.md`）。

## 文件

| 文件 | 内容 | 对应验收条件 |
|---|---|---|
| `00-index.md` | 本文件：范围、读法、与上游的边界 | — |
| `01-backlog.md` | 主清单 25 条（BL-01..BL-25），每条含问题描述 / 改造动作 / 影响面 / 前置依赖 / 验收判据 / 优先级 / 来源 | a1 |
| `02-coverage-map.md` | 上游 → 清单 双向映射表；F1 九条缺陷、F2 四条替换、F4 五条引入的逐条落点；门禁覆盖对照 | a1 |
| `03-gate-impact.md` | 每条判据挂到哪个门禁或探针；现有 6 道门禁的缺口；新增探针清单 | a2 |
| `04-card-plan.md` | 开卡计划：新开需求编号、并入既有卡的条目、拆分顺序与依赖 | a3 |
| `verify/f5_backlog_check.py` | 本清单的机器判据（`--all` 登记完整性 a1/a2/a3、`--selftest` 四条登记侧负控、`--probe` 运行时判据 BL-01/21/25、`--probe-selftest` 运行时判据的 7 负控 + 3 正控、`--item BL-NN` 单条登记自检） | a1/a2/a3 |
| `verify/f5_qa_probe.py` | 评审侧非作者独立探针（23 条判据 + 4 条变异负控，不 import 作者检查器） | a1/a2/a3 交叉验证 |

## 读法

- **编号**：`BL-NN` 是本清单的稳定编号，开卡后卡号回填到 `04-card-plan.md` 的 `card` 列，本文件不改编号。
- **优先级**：`P0` 阻断（不修则后续工作基于错误事实）、`P1` 严重（会导致门禁假绿或流程假绿）、`P2` 一般（一致性债）、`P3` 长期（质量水位）。
  与 F1 §4.2 的 P0/P1/P2/P3 完全一致，未做重排。
- **来源**：写上游稳定标识（`D-0`、`F2-L2-yaml-frontmatter`、`F3-DEP-01`），不写行号。
  行号会漂移，符号名不会。上游原文里的 `file:line` 保留在 `02-coverage-map.md` 作为一次性快照。
- **验收判据**：一律写成可执行的命令行。标 `（新增）` 的表示该探针尚不存在，需要在开卡时一并交付。
  标 `（现红）` 的表示当前仓库状态下这条命令是失败的 —— 这正是该条目的存在理由。

## 与上游的边界（不改什么）

- 不改 F1 / F2 / F3 / F4 的任何产物文件。本清单只在 `docs/architecture-3.0/f5-optimization-backlog/` 下新增。
- 不改任何 `pub trait` 签名（F3 B2）、不引 `reqwest`（F3 B3）、不整体接入 F3 的四个对标项目（F3 B1）。
- 不重开 F2 的「明确不替换」三项（sqlite-migrate / ooxml-container / doc-sniff）与 F4 的 10 条拒绝裁定。
  这些的处置见 `01-backlog.md` BL-25：只登记「不再评估」的锚，不产出改造动作。
- 不捡回已撤回的「F3-DEP 伪编号」结论（撤回提交 `bc1664cb`）。本清单引用的 F3-DEP 编号全部来自
  `docs/architecture-3.0/f3-benchmark/06-ecosystem-candidates.md` 的现行 18 条，且经 `scripts/f3_f4_closure_check.py` 校验与 F4 声明差异一致。

## 一条硬约束：reqwest 口径

本清单里凡涉及 `reqwest` 的判据（BL-10 的 G5 红线复核），口径固定为：

```
crates/*/Cargo.toml 依赖声明 0 条（3 处命中均为注释：crates/wsw-message/Cargo.toml:15、
crates/wsw-runtime/Cargo.toml:116-117），Cargo.lock 1 条（chromiumoxide 传递依赖）。
```

不得写成「全仓 0 命中」—— 那与事实不符，且会让判据自身变成假绿源。
