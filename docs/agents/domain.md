# 域文档（Domain Docs）

本仓库的域文档布局是 **single-context**：一个仓库共用一份根目录的 `GLOSSARY.md`，架构决定放在根目录的 `docs/adr/`。

没有 `GLOSSARY-MAP.md`，也不按子项目拆分 `GLOSSARY.md`（`crates/`、`workers/`、`apps/`、`integrations/rtis/` 都不各自建词表），全部词汇落在根目录那一份里。

`GLOSSARY.md` 目前尚未创建，这是正常的：`/domain-modeling` 在真正定下术语时才惰性创建它，本仓库同样留到第一次写下词条时再建。`docs/adr/` 已存在（ADR-001 ~ ADR-004 等），照常按下面规则读。

## 探索代码之前先读这些

- 根目录的 **`GLOSSARY.md`**；
- **`docs/adr/`**：读与你即将动手的区域相关的 ADR。single-context 布局下不存在 `src/<context>/docs/adr/` 这类分区目录。

这些文件缺失时**静默继续**。不要提示缺失，也不要主动建议先把它们建起来——`/domain-modeling`（经 `/grill-with-docs` 与 `/improve-codebase-architecture` 抵达）会在术语或决定真正落定时才创建。

## 文件结构

single-context 仓库（本仓库即此布局）：

```
/
├── GLOSSARY.md                        ← 共用一份，尚未创建
├── docs/adr/                          ← 架构决定
│   ├── ADR-001-naming-and-modular-repos.md
│   └── ...
└── crates/  workers/  apps/  integrations/ ...
```

## 使用词表里的词汇

输出里提到域概念时（issue 标题、重构提案、假设、测试名），用 `GLOSSARY.md` 定义的术语，不要漂移到词表明确避开的同义词。

需要的概念还不在词表里，本身就是一个信号：要么你在发明项目不用的语言（重新考虑），要么这里有真实缺口（记下来交给 `/domain-modeling`）。

## 与 ADR 冲突要显式指出

输出与既有 ADR 冲突时，明说而不是悄悄覆盖：

> _与 ADR-0007（event-sourced orders）冲突，但值得重开，因为……_
