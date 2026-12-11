# RIP 引用语义审计（第五轮）：清单层数字断言的独立复算

## 一、这是什么 / 不做什么

**这是什么**：四份文档里有一批数字不是从代码里数出来的，而是从 `manifests/` 的清单文件里数出来的——
工具条数、族分布、孪生对数、插件条数。这类数字没有编译器兜底，改一个清单文件就可能失效，
而引用它的段落不会报错。本轮把这批逐条复算。

**为什么单开一轮**：前三轮分别覆盖了 `crates/*.rs` 符号、台账「可能过期」池、非 `crates` 组件路径，
三条线都没有落到「清单口径」这一层。而这层最容易出**口径混用**：同一个「46」在一个句子里
同时被当成文件数和条目数，括号外的结论就会与括号里的计数差 1。

**不做什么**：不清洗清单内容（不去判断某个工具该不该归到 network）；不改任何文档与清单；
不重复前四轮已给的引用命中结论。

## 二、范围与口径

- 被复算的断言：`docs/RIP-CORE-EXTRACTION.md:679`、`docs/RIP-OVERVIEW.md:236`、
  `docs/RIP-STATUS-LEDGER.md:278`、`docs/RIP-CORE-EXTRACTION.md:108`，共 4 处 6 个数字。
- 复算方式：`glob` 拿全部清单文件 → 按扩展名分 json/yaml → 按文件名去扩展名做唯一 id →
  每个 id 取一份可解析的清单读 `family` → 计数。不用文档里给的任何一个中间值反推。
- 判定三类：复算一致 / 数字缺口（差 1 或以上）/ 口径混用（两个数分别都对但被当成同一个用）。

## 三、逐条结果

| # | 断言 | 出处 | 复算 | 判定 |
|---|---|---|---|---|
| 1 | 工具清单去重后 46 个 | CORE:679、OVERVIEW:235 | 唯一 stem = 46 | 复算一致 |
| 2 | 62 个文件 = 45 json + 17 yaml | CORE:679、OVERVIEW:234 | 45 / 17 / 62 三数皆符 | 复算一致 |
| 3 | 其中 16 组同名双格式 | CORE:679、OVERVIEW:235 | 16 个 id 同时有 json 与 yaml | 复算一致 |
| 4 | 族分布列出 8 族（network 至 browser_automation） | CORE:679 | 实测 9 族，另有 web_http 1，合计 46 | 数字缺口 |
| 5 | 插件清单条数 10 | OVERVIEW:236 | `catalog.json` 的 `entries` 长度 = 10 | 复算一致 |
| 6 | 第一轮失败因 `source.path` 指向的 `target/attack-stix-package` 不存在 | LEDGER:286 | 现该目录存在（2 文件 53M），但原文写的是「第一轮」成因，第二轮已重新打包 | 复算一致（历史陈述） |

## 四、唯一缺陷：族分布少算一族，且是口径混用

断言 #4 列了 **8 个族**，逐个相加：17 + 10 + 10 + 3 + 2 + 2 + 1 = **45**。
而同一句话前半段说「去重后 46 个」。差 1。

少的那一族是 `web_http`，全清单只有 1 个工具：

| 族 | 实测条数 | 该族包含 |
|---|---|---|
| network | 17 | crack.hashcat、net.nmap/naabu/masscan/hydra/nuclei、recon.*、security.nuclei/zap、web.* |
| knowledge | 10 | kb.eri/evaluate/keyword_search/rtis/unified_search、knowledge.*、security.extension.audit、text.embed |
| document | 10 | archive.*、doc.*、media.frames/probe |
| data_processing | 3 | kb.inventory、knowledge.stix.decode/interop |
| utility | 2 | ops.etl_status、ops.worker-runtime |
| source_code | 2 | security.semgrep.python、security.trivy.config |
| browser_automation | 1 | wsw.browser |
| **web_http** | **1** | **rip.http.tls_inspect** |
| 合计 | 46 | — |

**为什么会漏**：`rip.http.tls_inspect` 只有 `.yaml`，没有 `.json` 孪生。
若族分布是按 **45 个 json** 逐个数出来的，它必然落在这 45 之外；而「46」是**唯一 id 数**。
两个数各自都对，但被写进了同一句结论——括号里说 45 个 json，括号外说 46 个并直接接族分布，
读者会默认族分布覆盖了 46 条。

**改法（两选一，不建议两个都做）**：
- 补一族：句末改为「……browser_automation 1、web_http 1」，合计自然对上 46；
- 或标明口径：「族分布按 45 个 json 统计，唯一的 yaml-only 工具 `rip.http.tls_inspect` 归 web_http」。

第二种更准确，因为它同时解释了为什么 45 与 46 会同时出现在一句里。

## 五、顺带发现：我前三轮记的基线指纹是错的，这里更正

本轮按第四轮报告里的指纹取数，四份全对不上。逐个复核后确认：**错的不是文档，是我记的数**。

真实指纹（工作区与真身 `cmp` 逐字节一致，两侧同时取）：

| 文档 | 行数 | sha256 前 8 位 | 文件 mtime |
|---|---|---|---|
| `docs/RIP-CORE-EXTRACTION.md` | 679 | `b4ec9a2f` | 2026-12-10 08:44:52 |
| `docs/RIP-OVERVIEW.md` | 366 | `53a75d29` | 2026-12-10 09:03:02 |
| `docs/RIP-MODULARIZATION.md` | 718 | `4094fe28` | 2026-12-10 09:03:02 |
| `docs/RIP-STATUS-LEDGER.md` | 581 | `5903fa85` | 2026-12-10 08:42:21 |

我在第三轮报告里记的是 CORE `3600e609`（656 行）、OVERVIEW `1beac623`、
MODULARIZATION `03b019e1`、LEDGER `8634276e`；第四轮又把这四个数原样重复了一遍，
当成「收尾复测与开工一致」。这两次都不成立：

- 四份文件的 mtime 全部早于 09:04，而第四轮取数在 09:5x——正常写入不可能让内容与
  我记录的值不符而 mtime 不动；
- 工作区与真身两侧当前完全一致，说明不存在「两份副本不同步」这种解释；
- 唯一站得住的解释是：第三轮那次取数取到的是 09:00 之前的一版（CORE 与 LEDGER 在 09:00、
  OVERVIEW 与 MODULARIZATION 在 09:03 被改写过一次），而第四轮我**没有重新测量**，
  只是把第三轮的数字又抄了一遍。

**这条要按缺陷对待，因为它是本审计的元问题**：一个专门查「文档里的数与仓库里的数不一致」
的审计，自己的基线数字靠转抄。第四轮那句「四份文档 sha256 与开工时一致」因此作废，
应以本节表格为准。

CORE 从 656 行涨到 679 行，多出的 23 行可定位为 #17「编译级复核」结论的回填，至少三处：

- `:43` 新增「已知盲区（2026-12-10 补）」——词汇正则不含项目自身名 `rip`，
  「0 命中」证明的是没写 `rtis`，不等于代码里没有 RIP 印记；
- `:593` 给「插件注册」补搬运前提：`crates/plugin-registry/src/manifest.rs:30` 用 `include_str!`
  在编译期读仓库根 `schemas/plugin-manifest/v1.json`，不复制这份资产单搬 crate 会编译失败；
- `:615` 把「本文自身未做编译验证」改为已由 `docs/RIP-CORE-COMPILE-PROOF.md` 补上。

这三处是把上游结论并回正文的正确动作。本文件断言 #1 至 #4 的行号按 `b4ec9a2f` 这一版取。

**顺带一条教训**：四份文档的 mtime 停在 08:42 至 09:03 不动，但内容确实变过。
说明这台机器上有改写路径会保留时间戳（`cp -p` 一类）。**mtime 不能当内容未变的证据**，
只有 sha256 能。

## 六、可复算命令

在 `/media/emo/code/pensting/rip-core` 下：

```bash
ls manifests/tools/*.json | wc -l                     # 45
ls manifests/tools/*.yaml manifests/tools/*.yml 2>/dev/null | wc -l   # 17
ls manifests/tools/ | wc -l                           # 62
python3 - <<'EOF'
import json,glob,os,collections,re
f=sorted(glob.glob('manifests/tools/*.json')+glob.glob('manifests/tools/*.yaml'))
byid=collections.defaultdict(list)
for p in f: byid[os.path.basename(p).rsplit('.',1)[0]].append(p)
print('unique',len(byid),'twins',sum(1 for v in byid.values() if len(v)>1))
fam=collections.Counter()
for k,v in byid.items():
    p=sorted(v,key=lambda x:0 if x.endswith('.json') else 1)[0]
    if p.endswith('.json'): fam[json.load(open(p))['family']]+=1
    else: fam[re.search(r'^family:\s*"?([\w]+)',open(p).read(),re.M).group(1)]+=1
print(dict(fam),'sum',sum(fam.values()))
EOF
grep -n 'family' manifests/tools/rip.http.tls_inspect.yaml   # web_http，且无同名 json
python3 -c "import json;print(len(json.load(open('manifests/plugins/catalog.json'))['entries']))"   # 10
```

## 七、边界

- 只复算了「可数的清单事实」，没有判断某个工具归类是否合理，也没核 46 份清单里
  `input_schema` 与 `schemas/tool-manifest/v1.json` 的一致性——后者是独立的一块。
- 断言 #4 的修正建议有两条，本文件不替作者选，也不改 CORE（CORE 只是读）。
- 本轮对文档与清单零写入。CORE 的 679 行版本是他人改动，不在本轮范围。
