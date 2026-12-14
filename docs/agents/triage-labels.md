# Triage 标签

技能们用五个规范化的 triage 角色讲话。本文件把这些角色映射到本仓库 issue tracker 里实际使用的标签串。

| 角色名 | 本仓库标签 | 含义 |
| --- | --- | --- |
| `needs-triage` | `needs-triage` | 维护者需要先评估这张票 |
| `needs-info` | `needs-info` | 等报告者补充信息 |
| `ready-for-agent` | `ready-for-agent` | 已经写清，可交给 AFK 智能体 |
| `ready-for-human` | `ready-for-human` | 需要人来实现 |
| `wontfix` | `wontfix` | 不予处理 |

技能提到某个角色时（例如「打上可 AFK 的 triage 标签」），就用本表里对应的标签串。

改词汇时只改「本仓库标签」这一列，让它与实际使用的标签一致。

## Wayfinder 标签

`/wayfinder` 用自己的一套标签，与 triage 角色互不混用：

| 标签 | 用途 |
| --- | --- |
| `wayfinder:map` | 探索地图本身（一张 issue 承载 Notes / Decisions-so-far / Fog） |
| `wayfinder:research` | 研究类票 |
| `wayfinder:prototype` | 原型类票 |
| `wayfinder:grilling` | 追问/压测类票 |
| `wayfinder:task` | 实施类票 |

地图与其票**只带** `wayfinder:*` 标签，绝不再叠 triage 标签（如 `ready-for-agent`）：地图上的票是「做决定」，不是「实现工作」。
