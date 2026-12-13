---
name: kb-write-discipline
description: 写入任何知识库（poc 表 / RTIS / 笔记库）之前必读：先查重、再判断是否真增量、写后重建 FTS 索引。也用于「这次该写几条」「是不是重复了」的判断。
---

# 知识入库纪律

## 铁律

> 写任何一条知识前，必须先 `rtis-search` 查一次。查不到明确的同义条目才写。

### 检索（必做，缺一不可）

```bash
cd /media/emo/code/pensting/rip-core
echo '{"cmd":"search","q":"核心判据 换三种说法","limit":10}' | ./target/debug/rtis-search integrations/rtis/knowledge.db
```

也可以用 MCP：`mcp__rtis__redteam_poc_search`。

**查四步**：
1. 用**判据**查，不是用标题查（标题是自己起的名，查不到不代表没有）。
2. 至少三组词、三种说法：中文术语 / 同义变体 / 英文缩写。
3. 看 `score` 与 `code`，不看标题像不像。score > 1.5 且 code 语义相同 → 重复，改原条目。
4. 拿不准就 `redteam_poc_get` 取全文比「判据 + 结论口径」。

### 判定

| 情况 | 动作 |
|---|---|
| code 语义相同 | 改原条目（补实测数字、升 evidence_level），不新增 |
| 判据相同、场景不同 | 原条目里加一节 |
| 覆盖是原条目的真子集 | 不写，补证据 |
| 判据确实不同 | 新建，正文写「与 900xxx 的区别」 |

**一次演练真正新增的判据通常 ≤3 条。准备写 10 条以上 = 大概率在给旧判据换标题。**

### 写后必做

```bash
echo '{"cmd":"rebuild"}' | ./target/debug/rtis-search integrations/rtis/knowledge.db
# → {"indexed":N,"ok":true}
```

**不要**手动 `INSERT INTO poc_fts SELECT ... FROM poc` —— 会漏 jieba 分词（`segment()`），中文变整串，单字全查不到，只能靠 rebuild 修。

### 用词纪律

标题和 tags 里要有**两字以上、jieba 会整词保留**的词：`查重` `去重` `幂等` `并发` `可行性` `钳制` `校验顺序` `枚举` `限速` `租户`。
避免只用 `超卖`（会切单字）、长复合词（易拆）。

## 真实翻车记录（2026-12）

依据「本批实测有价值」写了 13 条 rule/method，自查发现 **12 条**与库里 900480–900517 实质重复（同判据换标题）：429 阈值 oracle / 灰云源站 / 限速桶键 / ECDH 闸门 / 多面板会话隔离 / 签名绑定四维 / tarpit+vhost / 付费墙 fail-closed / asset 越权…

代价：连 `poc` 行、`poc_fts` 索引、`pocs/<code>/` 目录一起删回，还污染了检索结果（同一判据 3–4 条分票，真实命中被稀释）。

## 反知识

- ❌ 「我记得库里没有」——记忆不可靠
- ❌ 「标题不一样就是新的」——标题不是库索引
- ❌ 「多写几条没坏处」——分票稀释真实命中
- ❌ 先写后查——删起来要连带清索引与目录
