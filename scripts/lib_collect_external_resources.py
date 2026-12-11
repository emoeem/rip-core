#!/usr/bin/env python3
"""收集「包外资源引用」并复制进解包目录（E10 C2 第二阶段的配套步骤）。

有些 crate 用 `include_str!("../../../schemas/...")` 把仓库级单一真源（SARIF schema、
plugin manifest schema、migrations SQL）编译期内嵌。这类引用有两个性质：

  1. 它**不是**依赖闭包问题——关掉 vendor、缩小 members 都不会让它消失；
  2. 它**是**真实的分发问题——把目录拷出去，构建就红。

所以本脚本不判定自足与否，只做两件事：把包外资源按仓库相对路径补进解包目录，
并把清单打出来（清单进报告，谁维护谁看得见）。

用法：lib_collect_external_resources.py <plan.json> <解包目录>
输出：JSON 列表打到 stdout（仓库相对路径，已排序、去重）。
"""
import json
import os
import re
import shutil
import sys

INCLUDE = re.compile(
    r'include_(?:str|bytes)!\s*\(\s*(?:concat!\s*\((.*?)\)|"([^"]+)")\s*,?\s*\)',
    re.S,
)


def literals(body: str):
    return re.findall(r'"([^"]+)"', body or "")


ENV_MANIFEST = re.compile(r'env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)')

# 编译期读**目录**的宏：refinery 的 `embed_migrations!("../../migrations_pg")` 会把
# 目录下所有 .sql 编进二进制；目录不在，proc macro 直接 panic。
EMBED_DIR = re.compile(r'embed_migrations!\s*\(\s*"([^"]+)"\s*\)')


def resolve_concat(body: str, crate_dir: str):
    """把 `concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/x.json")` 还原成仓库路径。

    两种 `concat!` 形态都要支持：
      * `env!("CARGO_MANIFEST_DIR")` —— 展开成该 crate 的目录（`crates/<name>`）；
      * 裸字面量 `"/../.."` —— 原样拼接。
    直接对整段做 `re.findall('"..."')` 会把 `CARGO_MANIFEST_DIR` 本身当成路径片段，
    拼出来的东西既不是包内也不是包外，属于静默错误，所以这里按出现顺序逐段消费。
    """
    out, pos = [], 0
    token = re.compile(r'env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)|"([^"]*)"')
    for m in token.finditer(body):
        if m.group(1) is None:
            out.append(crate_dir)
        else:
            out.append(m.group(1))
        pos = m.end()
    if pos == 0:
        return None
    return "".join(out)


def main() -> int:
    plan = json.load(open(sys.argv[1]))
    work = sys.argv[2]
    outside, missing, dirs_outside = [], [], []
    for name in plan["order"]:
        cdir = plan["dirs"][name]
        prefix = cdir.rstrip("/") + "/"
        for root, _dirs, files in os.walk(cdir):
            for f in files:
                if not f.endswith(".rs"):
                    continue
                src = os.path.join(root, f)
                text = open(src, encoding="utf-8", errors="replace").read()
                for m in INCLUDE.finditer(text):
                    # 两种写法：`include_str!(concat!("a", "b"))` 取 group(1) 再拆引号；
                    # `include_str!("a")` 直接就是字面量本身（group(2)，不带引号）。
                    if m.group(1) is not None:
                        # concat! 形态：可能含 env!("CARGO_MANIFEST_DIR")。
                        # 拼出来的已经**相对仓库根**，不能再拼源文件目录。
                        joined = resolve_concat(m.group(1), cdir)
                        lits = [] if joined is None else [joined]
                        from_repo_root = True
                    else:
                        lits = [m.group(2)]
                        from_repo_root = False
                    for lit in lits:
                        if from_repo_root:
                            tgt = os.path.normpath(lit)
                        else:
                            tgt = os.path.normpath(os.path.join(os.path.dirname(src), lit))
                        if not os.path.exists(tgt):
                            missing.append((name, src, tgt))
                        elif not tgt.startswith(prefix):
                            outside.append((name, tgt))
                # 目录形态（embed_migrations!）：整目录拷贝，路径同样相对源文件。
                for m in EMBED_DIR.finditer(text):
                    # refinery 的路径相对 **CARGO_MANIFEST_DIR**（crate 根），不是源文件。
                    tgt = os.path.normpath(os.path.join(cdir, m.group(1)))
                    if not os.path.isdir(tgt):
                        missing.append((name, src, tgt))
                    elif not tgt.startswith(prefix):
                        dirs_outside.append((name, tgt))
    for name, tgt in dirs_outside:
        dst = os.path.join(work, tgt)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        if not os.path.exists(dst):
            shutil.copytree(tgt, dst)
            print(f"[INFO] {name}: 包外目录 {tgt}", file=sys.stderr)
    for name, tgt in outside:
        dst = os.path.join(work, tgt)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        if not os.path.exists(dst):
            shutil.copyfile(tgt, dst)
            print(f"[INFO] {name}: 包外资源 {tgt}", file=sys.stderr)
    for name, src, tgt in missing:
        # 悬空 include 在仓库里也会编译失败，这里是提前暴露，不是本脚本的判定项。
        print(f"[WARN] {name}: {src} 引用的 {tgt} 不存在", file=sys.stderr)
    listed = sorted({t for _n, t in outside} | {t for _n, t in dirs_outside})
    print(json.dumps(listed, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
