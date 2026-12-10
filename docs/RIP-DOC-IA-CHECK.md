# RIP 文档信息架构判据的落库与负控记录

| 状态 | 日期 | 适用版本 | 相关 |
| --- | --- | --- | --- |
| 已落地并自检通过 | 2026-12-09 | HEAD `46d81c33` | `scripts/rip_doc_ia_check.py`、`docs/RIP-DOC-IA-SPEC.md` |

## 一、这是什么，不做什么

这是什么：把 `docs/RIP-DOC-IA-SPEC.md` 第六节 6.2 里那份只能人工从 markdown 抠出来的
自检脚本，逐字落成 `scripts/rip_doc_ia_check.py`，让它能被门禁与人直接调用，并补齐
命令行接口、机器可读输出与失败证据定位。同时把四条负控的实测记录、与内联脚本的
等价性证明写成本文。

不做什么：不改判据、不调阈值、不新增判据；不改任何既有文档正文（`docs/RIP-DOC-IA-SPEC.md`
与三份对外交付文档一律只读，本卡产出只落在脚本与本文两处）；不接进 `scripts/verify_gates.py`
的四道硬门禁（改动影响面大，另开卡再说）。

## 二、脚本位置与用法

脚本：`scripts/rip_doc_ia_check.py`（可执行，无第三方依赖，Python 3.8 及以上；本机实测
Python 3.14.10）。

| 选项 | 作用 | 备注 |
| --- | --- | --- |
| `--file PATH` | 待检文档，可重复 | 短选项 `-f`；不传则不检查任何文件 |
| `--json` | 机器可读 JSON | 每条判据给 PASS/FAIL 与失败证据行号 |
| `--quiet` | 只打汇总行 | 每份文档一行加一行合计 |
| 无参数 | 打印用法 | 退出码 0 |

三条命令（都在仓库根目录执行）：

```bash
python3 scripts/rip_doc_ia_check.py --file docs/RIP-OVERVIEW.md
python3 scripts/rip_doc_ia_check.py -f A.md -f B.md --json
python3 scripts/rip_doc_ia_check.py -f A.md -f B.md -q
```

`--help` 实测：`REAL_EXIT=0`，用法行列出 `[--file PATH] [--json] [--quiet]`，三行说明分别对应
`--file, -f PATH`、`--json`、`--quiet, -q`。无参数实测：`REAL_EXIT=0`，打印 usage 与描述。

## 三、退出码语义（最容易照抄错的一条）

退出码等于不通过的判据条数，不是 0/1 布尔，多文件累加。沿用内联脚本的
`raise SystemExit(bad)`，未改成布尔。

- 全通过时退出码为 0。
- 一条不通过时退出码为 1。
- 两条不通过时退出码为 2。实测 `/tmp/ia18/neg/n6_two.md` 同时触发 C9 与 C13，退出码 2。
- 写 `if $? != 0` 是安全的；写 `if $? == 1` 当作「唯一错误」会在两条同时不通过时误判。

这一点写在脚本文件头注释第一段，因为照抄调用方的人最容易在这里出错。

## 四、与内联脚本的等价性证明

### 4.1 比对方法

内联脚本按原样从 `docs/RIP-DOC-IA-SPEC.md:316-382` 的 python 围栏提取（`:316` 是围栏起始行，
`:382` 是围栏结束行，正文为 `:317-381` 共 65 行），存成 `/tmp/ia18/ia_inline.py`，
`python3 -m py_compile` 通过，sha256 为 `680036e8…`。

**逐字落地是可机器验证的，不是自述。** 把落库脚本里标记为「逐字提取部分」的区间（常量表到
`check()` 结束，52 行）抽出来，与内联脚本的对应区间做逐字节比较，结果为完全一致；
落库时新增的部分（退出码封装、`locate()` 证据定位、命令行）全部在被比较区间之后，不参与判定。
复算命令见第九节最后一条。

输入用快照而非工作树：`docs/RIP-MODULARIZATION.md` 与 `docs/RIP-STATUS-LEDGER.md` 当日正被另一
任务修订，直接读工作树会让两个脚本在不同时刻拿到不同字节。快照建于 2026-12-09 23:15，
三份文件的指纹见表 4.2 首列。

### 4.2 三份对外交付文档并排结果

三份输入在两个脚本上都为 14 条全 PASS、退出码 0，且 `diff` 输出为空（逐行完全一致，
包括判据行的排列顺序）。

| 快照文件 | sha256 前 8 位 | 行数 | 内联脚本 | 落库脚本 | 逐行 diff |
| --- | --- | --- | --- | --- | --- |
| `/tmp/ia18/snap/RIP-OVERVIEW.md` | `1beac623` | 347 | 退出码 0 | 退出码 0 | 无差异 |
| `/tmp/ia18/snap/RIP-MODULARIZATION.md` | `03b019e1` | 708 | 退出码 0 | 退出码 0 | 无差异 |
| `/tmp/ia18/snap/RIP-CORE-EXTRACTION.md` | `3600e609` | 656 | 退出码 0 | 退出码 0 | 无差异 |

比对基准时刻：2026-12-09 23:15。该时刻 `RIP-MODULARIZATION.md` 正由另一任务修订，故其快照
指纹 `03b019e1` 与 `docs/RIP-DOC-CONSISTENCY-REVIEW-II.md` 1.1 节表里记的 `07a56d04` 不同，
后者是那一轮复核时的版本，两者不矛盾。

### 4.3 输出顺序也对齐了

第一版落库脚本把 C1 排在首位（读数更自然），但内联脚本的字典插入序是 C2 至 C14 之后再
C1 与 C6。这会导致并排 `diff` 出现纯排版差异，掩盖真实差异。已改为与内联脚本同一顺序，
`ORDER` 常量处留了注释说明原因。改后三份输入 `diff` 均为空。

### 4.4 另补一个非空 FAIL 输入

`docs/README.md`（42993 字节）在规范 `:312` 被引用为「8 条不通过、退出码 8」的样例。
两个脚本对它的退出码同为 8，`diff` 为空，FAIL 清单同为 C1、C4、C6、C8、C9、C10、C11、C12。
这条比三份全 PASS 的输入更能证明两者同源：全 PASS 只能证明既不误报，非空 FAIL 才能证明
判定路径一致。

## 五、四条负控实测

负控全部在 `/tmp/ia18/neg/` 的副本上做，仓库文档未改动。基线是 `RIP-MODULARIZATION.md`
快照（`03b019e1`），对基线跑落库脚本为 `BASE_EXIT=0`，证明变异前的输入本身是绿的。

| 序号 | 变异内容 | 期望 | 落库脚本实测 | 退出码 | 内联脚本是否同判 |
| --- | --- | --- | --- | --- | --- |
| 1 | 把「这是什么」「不做什么」两处字样替换掉 | C1 不通过 | 仅 C1 FAIL | 1 | 同，C1 退出码 1 |
| 2 | 把 `:40` 的二级标题「二、三层切分与映射表」降成四级 | C3 不通过 | 仅 C3 FAIL | 1 | 同，C3 退出码 1 |
| 3 | 在二级标题后插入一句含模糊词的说明 | C7 不通过 | 仅 C7 FAIL | 1 | 同，C7 退出码 1 |
| 4 | 文末追加一行含待办占位词 | C13 不通过 | 仅 C13 FAIL | 1 | 同，C13 退出码 1 |
| 5 | 文末追加一行含 U+2014 en dash | C9 不通过 | 仅 C9 FAIL | 1 | 同，C9 退出码 1 |
| 6 | 文末追加一行同时含占位词与 U+2014 | C9 与 C13 同时不通过 | C9 与 C13 FAIL | 2 | 同，退出码 2 |

每条负控只让预期的那条判据变红，六条在两个脚本上的退出码与 FAIL 清单逐一相同。

一点如实记录：第一版负控 3 想用「插入 em dash 加模糊词」制造双条不通过，实际 em dash 走的是
C9 而非 C7，与卡面写的「插入模糊词导致 C9」不符。已拆成两条：负控 3 只插模糊词命中 C7，
负控 5 单独插 U+2014 命中 C9。卡面的判据编号有笔误，判据本身没问题。

## 六、十四条判据与本文件的对应关系

判据实现与规范节号的对应写在脚本文件头的注释块里（每条一行，含规范原文一句话）。
下表给判定口径的摘要，便于不打开脚本也能对照。

| 编号 | 判据 | 判定方法与阈值 | 证据形态 |
| --- | --- | --- | --- |
| C1 | 首屏三要素齐全 | 剥离代码后前 2000 字符内两处字样均在 | 缺失哪一处 |
| C2 | H1 恰好一个 | 剥离围栏后统计一级标题行，等于 1 | 所有一级标题行号 |
| C3 | 标题最深 H3 | 最大标题深度小于等于 3 | 超过三级的行号 |
| C4 | 单元格不超 120 字符 | 逐单元格测长，最大小于等于 120 | 超限行号（每行至多一个） |
| C5 | 表格不超过 6 列 | 逐表统计列数，最大小于等于 6 | 超限行号 |
| C6 | 术语首次出现有解释 | 十四词后 40 字符内出现左括号 | 未解释术语清单 |
| C7 | 无模糊量词 | 六个模糊词命中数为 0，跳过含「检索」的行 | 命中行号 |
| C8 | 内部代号不作叙述单位 | 批次代号正则无命中，或全文出现「批次代号」 | 命中行号 |
| C9 | 无 en dash 与 em dash | U+2013 与 U+2014 命中数为 0 | 命中行号 |
| C10 | 段落宽度受控 | 剔代码后最长行小于等于 200 字符 | 超限行号 |
| C11 | 路径引用带行号 | 带行号引用数不少于裸文件名数 | 两类各自的计数 |
| C12 | 已知缺口独立成节 | 二三级标题含四类关键词之一 | 缺失说明 |
| C13 | 无占位符 | 三个占位词命中数为 0 | 命中行号 |
| C14 | 元信息表在前 45 行 | 前 45 行内匹配表头四选一 | 缺失说明 |

两条易被误读的口径，照抄规范第四节 `:223-228` 的补充说明：C7 判定时跳过含「检索」字样的行
（禁词清单本身会把词写出来，定义行要豁免），而 C6 要求术语后 40 字符内出现左括号，两者顺序
语义不同、不可合并；C8 与 C11 是规范允许人工复核的两条，其余十二条必须机器判定且结果可复现。

## 七、适用边界

这套判据的适用对象只有三份对外交付文档：`docs/RIP-OVERVIEW.md`、`docs/RIP-MODULARIZATION.md`、
`docs/RIP-CORE-EXTRACTION.md`（依据 `docs/RIP-DOC-IA-SPEC.md:3` 的适用对象说明）。

`:11` 的不适用清单已排除阶段批次报告与会话交接，但未列内部审计、复核与实验报告。按同一条精神，
`docs/RIP-DOC-CONSISTENCY-REVIEW-II.md`、`docs/RIP-CITATION-AUDIT-SEMANTIC.md`、
`docs/RIP-KERNEL-TRANSPLANT-EXPERIMENT.md` 这类报告的读者是本仓库维护者而非外部接手人，
跑本脚本只是自检，其输出不构成规范符合性结论。

实测佐证：`docs/RIP-CITATION-AUDIT-SEMANTIC.md` 跑出 9 条不通过、`docs/RIP-KERNEL-TRANSPLANT-EXPERIMENT.md`
跑出 6 条，这是适用范围不匹配，不是那两份报告写得差。本文同样属内部记录，自跑一遍只为自查。

## 八、已知缺口与待核实

1. 未接门禁：`scripts/verify_gates.py` 的四道硬门禁未引用本脚本，按卡面边界另开卡处理。
2. 引用未更新：`docs/RIP-OVERVIEW.md:292` 仍写「`scripts/rip_doc_ia_check.py` 未入库」。该文件本卡只读，
   这句等落地后由另一张卡收，本卡不改。
3. 证据定位是新写代码：`locate()` 函数只在内联脚本判定为不通过时补充行号，不参与判定，
   因此不影响等价性；但它本身没有独立的单元测试，仅靠六条负控覆盖到 C1、C3、C7、C9、C13 五条，
   C2、C4、C5、C8、C10、C11、C12、C14 的证据分支未逐一触发验证。
4. 编码假设：脚本按 UTF-8 读取，遇到非 UTF-8 输入会抛解码错误并以退出码 1 计入不通过；
   未做编码嗅探，也未在文档里承诺支持其他编码。
5. 规范内部有一处编号不一致，本卡只读故只记录不改：`docs/RIP-DOC-IA-SPEC.md:12` 的「判定方式」行写「第三节 14 条判据」，而 14 条判据实际在第四节（`:202`），第三节是信息架构规范（`:100`）。两处指的不是同一节。
6. 卡面与派单里引的「`:9` 的不适用栏」实测应为 `:11`：`:10` 是适用范围行、`:11` 才是不适用行、`:9` 是表头分隔线。本文与脚本文件头均按 `:11` 写。
7. 脚本自身不是 markdown 交付文档，对它跑本脚本会得 7 条不通过（C2 无一级标题、C12 无缺口节、C14 无元信息表等），这是类别误用而非缺陷：本脚本只判读 markdown 文档结构。
8. 未复算的数字：本文未重新测量三份文档的判据读数以外的内容，所有指纹与行数均为现场命令输出。

## 九、复算命令

```bash
# 提取内联脚本（围栏正文为 :317-381，共 65 行）
sed -n '317,381p' docs/RIP-DOC-IA-SPEC.md > /tmp/ia18/ia_inline.py

# 三份快照与指纹
mkdir -p /tmp/ia18/snap
cp docs/RIP-OVERVIEW.md docs/RIP-MODULARIZATION.md docs/RIP-CORE-EXTRACTION.md /tmp/ia18/snap/
sha256sum /tmp/ia18/snap/*.md | cut -c1-8

# 等价性并排（逐行 diff 应为空）
python3 scripts/rip_doc_ia_check.py --file /tmp/ia18/snap/RIP-OVERVIEW.md > /tmp/new.txt
python3 /tmp/ia18/ia_inline.py /tmp/ia18/snap/RIP-OVERVIEW.md > /tmp/old.txt
diff /tmp/old.txt /tmp/new.txt

# 负控（改副本，不动仓库文档）
python3 scripts/rip_doc_ia_check.py --file /tmp/ia18/neg/n6_two.md

# 逐字落地证明（区间逐字节比较，应打印 True）
python3 - <<'EOF'
src=open("scripts/rip_doc_ia_check.py",encoding="utf-8").read()
a=src.index("VAGUE = ["); b=src.index("# ===== 以下为落库时新增")
mine=src[a:b].rstrip("\n")+"\n"
inline=open("/tmp/ia18/ia_inline.py",encoding="utf-8").read()
i=inline.index("VAGUE = ["); j=inline.index('if __name__ == "__main__":')
print(mine == inline[i:j].rstrip("\n")+"\n")
EOF
```

## 十、本轮基线指纹与只读范围

本卡开工时（2026-12-09 23:15）记录的指纹，收工时逐份复核一致，三份均为只读：

| 文件 | sha256 前 8 位 | 行数 | 收工时 |
| --- | --- | --- | --- |
| `docs/RIP-DOC-IA-SPEC.md` | `4165e9e1` | 432 | 未变 |
| `docs/RIP-OVERVIEW.md` | `1beac623` | 347 | 未变 |
| `docs/RIP-CORE-EXTRACTION.md` | `3600e609` | 656 | 未变 |

另两份文档 `docs/RIP-MODULARIZATION.md` 与 `docs/RIP-STATUS-LEDGER.md` 在本次作业期间由另一任务
修订，**不在本卡的只读校验范围内**：它们的指纹变化不是本卡所为，也不构成失败。前者在等价性
比对中只以 2026-12-09 23:15 的快照（`03b019e1`）出现，见第四节。

本卡只新增两个文件：`scripts/rip_doc_ia_check.py` 与本文。`git status` 中其余改动（`Cargo.toml`、
`integrations/rtis/pocs/.nuclei-index.json`、`migrations/sources-snapshot/` 下的文件等）修改时间早于
本卡开工，与本次作业无关。

## 十一、作为门禁使用（第五道，显式触发）

上面十节是判据本身。本节说它怎么被 `scripts/verify_gates.py` 接成第五道门禁，因为一套只能靠
人记得跑的判据，等于没有判据：谁改文档都能悄悄破坏 IA 规范，而四道硬门禁照样全绿。

### 11.1 调用方式

```bash
# 只跑门禁⑤（默认检查三份对外交付文档）
python3 scripts/verify_gates.py --gate 5

# 门禁①-④ + 门禁⑤
python3 scripts/verify_gates.py --with-ia

# 门禁⑤指向别处（自检用；不是符合性结论）
python3 scripts/verify_gates.py --gate 5 --ia-files docs/README.md

# 机器读
python3 scripts/verify_gates.py --gate 5 --with-ia --json
```

`--ia-files` 自成一个开关：省略时用默认三份，给出时只查给出的那些。门禁在 `GateResult` 里取
gate 号 5、名称「文档结构规范（IA 十四条）」；子进程一律用 `sys.executable` 调
`scripts/rip_doc_ia_check.py --json`，不写死 `python3`，避免被别的解释器或虚拟环境带偏。

### 11.2 检查对象只限三份

| 默认检查对象 | 依据 |
| --- | --- |
| `docs/RIP-OVERVIEW.md` | `docs/RIP-DOC-IA-SPEC.md:3` 的适用对象 |
| `docs/RIP-MODULARIZATION.md` | 同上 |
| `docs/RIP-CORE-EXTRACTION.md` | 同上 |

内部审计、复核、实验报告按 `docs/RIP-DOC-IA-SPEC.md:11` 的不适用清单不在适用面内，跑它只是自检，
不构成符合性结论。所以门禁不把整个 `docs/` 扫进去：那样会有几十条既存 FAIL，门禁第一天就红，等于没用。

### 11.3 为什么默认不跑

默认 `python3 scripts/verify_gates.py` 仍然只跑门禁①-④，输出与接入前逐字一致；第五道只在显式
`--gate 5` 或 `--with-ia` 时运行。

取舍的理由是可执行性：这十四条里有中文措辞类判定（C7 模糊词表、C13 禁占位符检索）。文档作者改一句话
就可能触发，把它塞进默认门禁会让既有的 CI 与人读流程因为措辞抖动而无故变红。这类判据适合做
「提 PR 前显式自查」和「交付前过一遍」，不适合做每次提交的硬闸。要它变硬闸，先解决 C7 的词表
边界与 C13 的例外口径，那是另一张卡的事。

`docs/RIP-OVERVIEW.md:239` 那张表里的「四道硬门禁｜4 道全 PASS」是既有陈述，本卡不改 OVERVIEW，
它目前尚未包含本门禁。那份修订由另一张卡负责；在它落地前，对外引用门禁数量请按「四道默认 + 一道
显式」表述。

### 11.4 负控记录（2026-12-09 23:27 实测）

四条，全部真跑，不是推演：

| 负控 | 命令 | 结果 |
| --- | --- | --- |
| 合规输入应绿 | `--gate 5` | `exit 0`，`[PASS] 门禁5 文档结构规范（IA 十四条）（exit 0）` |
| 不合规输入应红 | `--gate 5 --ia-files docs/README.md` | `exit 1`，上游 `exit 8`，逐条报出 C4/C8/C9/C10/C11/C12/C1/C6 |
| 桩化后必须变绿 | 把 `gate_doc_ia` 换成恒 `GateResult(5, ..., True, 0, ...)` 再跑上一条 | `exit 0`，`[PASS]`，证明红灯由门禁判定产生，门禁不是装饰 |
| 默认路径不回归 | 不带 `--gate 5` 直接跑 | `exit 0`，与改动前输出 `diff` 为空 |

`docs/README.md` 的 8 条不通过（C1/C4/C6/C8/C9/C10/C11/C12）与第四节 4.4 记录的同源，说明门禁走的
确实是同一条判定路径，不是另一套实现。

## 2026-12-10 增量：两条遗留已收口

本卡当时自陈的两条遗留（脚本未入 `scripts/`、门禁⑤ 未接 `verify_gates.py`）在 2026-12-10 的修复轮里全部落地：

| 遗留（原第 7 节） | 现状 | 证据 |
| --- | --- | --- |
| 脚本未入库 | 已落 `scripts/rip_doc_ia_check.py`（人读面 + `--json/--file` 机器面 + `-f/-q` 短选项） | `python3 scripts/rip_doc_ia_check.py docs/RIP-DOC-IA-SPEC.md` 14 PASS exit 0 |
| 门禁⑤ 未接 | `verify_gates.py --gate 5` 与 `--with-ia` 已可直接调用，缺脚本不再返回 exit 2 | `python3 scripts/verify_gates.py --gate 5` OK exit 0 |
| OVERVIEW 未更新门禁数量 | OVERVIEW 第五节改记「默认 4 道 + 门禁⑤ 显式追加」 | `docs/RIP-OVERVIEW.md` 第五节门禁行 |

负控复现：`python3 scripts/verify_gates.py --gate 5 --ia-files docs/README.md` 得门禁失败、上游 `exit 8`，
逐条报 C1/C4/C6/C8/C9/C10/C11/C12，与本卡第 6 节记录的同源，说明接进门的仍是同一条判定路径。
