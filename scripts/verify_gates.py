#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""F6 硬门禁统一编排器（不实现任何检查逻辑，只串接 F2/F4 的既有检查器）。

涉及 Cargo 的门禁①③先用 metadata --offline --locked 校验工作区锁，失败立即停止。
默认门禁（REQ-2026-001-06，任一不通过不允许合并）：
  门禁① 模块间接口契约测试 —— 复用 F2 的 `cargo run -p knowledge-contracts --bin check_contracts`。
  门禁② 依赖方向静态检查 —— 复用 F4 的 `scripts/arch_dep_check.py`。
  门禁③ 单模块可独立构建与独立测试 —— 对指定的 L1/L2 模块逐 `cargo build/test -p <crate>`。
  门禁④ 命名规范（ADR-001）—— `scripts/naming_check.py`：crate/bin/manifest 三层命名。

门禁⑥ 跨 crate 错误码表一致性（A3）—— `scripts/generate_error_catalog.py --check`：
  真源是源码里的 `pub enum *Error`，码表是生成物；不一致即失败（禁止手工漂移）。
  这条门禁是默认集的一部分（纯静态、无编译、不改文件）。

第五道门禁（显式触发，默认不跑）：
  门禁⑤ 文档结构规范（IA 十四条）—— 复用 `scripts/rip_doc_ia_check.py`。
  默认检查对象只限三份对外交付文档（docs/RIP-DOC-IA-SPEC.md:3 的适用对象）；
  内部审计/复核/实验报告不在适用面内（同文件 :11 的不适用清单），不扫整个 docs/。
  **默认不跑**：这十四条里有中文措辞类判定（C7 模糊词表、C13 禁 TODO），作者改一句话
  就可能触发；塞进默认门禁会让既有 CI 与人读流程因文档风格抖动而红。要跑必须显式
  `--gate 5` 或 `--with-ia`。

设计原则（F6 不重写检查器）：
  * 本脚本只做「调用 → 收集退出码 → 透传定位信息 → 汇总退出码」，检查语义完全
    由上游检查器承担。上游定位信息（file:line / 契约条目 / 违规边）原样透传，
    满足 F6 验收 a4「失败信息能定位，不是只报『检查失败』」。
  * 全部依赖已由 workspace 锁定（cargo --offline / vendored），无新依赖。

用法：
    python3 scripts/verify_gates.py                 # 人读，退出码 0/1/2
    python3 scripts/verify_gates.py --json          # 机器读
    python3 scripts/verify_gates.py --gate 2        # 只跑门禁②
    python3 scripts/verify_gates.py --gate 4        # 只跑门禁④（命名规范）
    python3 scripts/verify_gates.py --gate 5        # 只跑门禁⑤（文档结构规范）
    python3 scripts/verify_gates.py --with-ia       # 默认门禁 + 门禁⑤
    python3 scripts/verify_gates.py --gate 5 --ia-files docs/README.md   # 门禁⑤指向指定文档
    python3 scripts/verify_gates.py --modules knowledge-contracts tool-registry  # 门禁③覆盖模块
    python3 scripts/verify_gates.py --target-dir /path/to/target  # 共享编译缓存

退出码：0 = 选中的门禁全通过；1 = 至少一道门禁失败；2 = 编排器自身错误（缺文件/参数）。
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

# 门禁③默认覆盖：一个 L1（knowledge-contracts 纯契约）+ 一个 L2（tool-registry 注册表）。
DEFAULT_MODULES: tuple[str, ...] = ("knowledge-contracts", "tool-registry")

# 门禁⑤默认检查对象：仅三份对外交付文档（docs/RIP-DOC-IA-SPEC.md:3）。
# 依据同文件 :11 的不适用清单，内部审计/复核/实验报告跑它只是自检，不构成符合性结论，
# 因此不许顺手把整个 docs/ 扫进来（那样会有几十条既存 FAIL，门禁第一天就红）。
DEFAULT_IA_FILES: tuple[str, ...] = (
    "docs/RIP-OVERVIEW.md",
    "docs/RIP-MODULARIZATION.md",
    "docs/RIP-CORE-EXTRACTION.md",
)

# 门禁③覆盖 L1/L2 模块（layers.json 的 layer ∈ {1,2}）。默认值即验收 a3 的 2 个实测。
ALL_L1_L2: tuple[str, ...] = (
    "knowledge-contracts",  # L1 十模块接口契约
    "intel-db",             # L1 情报仓储 + 编排（V-01 待拆）
    "quality-engine",       # L1 质量评估
    "resource-engine",      # L1 资源候选
    "audit-engine",         # L1 审计事件
    "tool-engine",          # L2 工具执行引擎
    "tool-registry",        # L2 工具注册表
    "plugin-registry",      # L2 插件注册表
    "plugin-runtime",       # L2 插件运行时
    "runtime-gateway",      # L2 Runtime 网关
    "context-broker",       # L2 上下文装配
    "search-engine",        # L2 检索索引
    "unified-search",       # L2 统一检索面
    "document-router",      # L2 文档路由
    "report-engine",        # L2 报告生成
    "research-engine",      # L2 研究能力（V-08 mock）
    "verification-engine",  # L2 验证与回放
)


@dataclass
class GateResult:
    gate: int
    name: str
    ok: bool
    exit_code: int
    output: str = ""
    findings: list[str] = field(default_factory=list)  # 定位信息（file:line / 契约条目 / 违规边）


def run(cmd: list[str], cwd: Path, env: dict, *, stderr_only: bool = False) -> tuple[int, str]:
    """返回退出码与合并输出。metadata 丢弃大型 JSON，只保留诊断。"""
    try:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            env=env,
            stdout=subprocess.DEVNULL if stderr_only else subprocess.PIPE,
            stderr=subprocess.PIPE if stderr_only else subprocess.STDOUT,
            text=True,
            timeout=1800,
        )
        return proc.returncode, proc.stderr if stderr_only else proc.stdout
    except FileNotFoundError as e:
        return 2, f"编排器错误：命令不存在 {cmd[0]}（{e}）"
    except subprocess.TimeoutExpired:
        return 2, f"编排器错误：命令超时 {' '.join(cmd)}"


def gate_contracts(cwd: Path, env: dict) -> GateResult:
    """门禁①：契约测试。cargo run -p knowledge-contracts --bin check_contracts。"""
    cmd = [
        "cargo", "run", "-p", "knowledge-contracts",
        "--bin", "check_contracts", "--offline", "--locked",
    ]
    code, out = run(cmd, cwd, env)
    findings = [l for l in out.splitlines() if l.strip() and not l.startswith("   Compiling") and not l.startswith("    Finished") and not l.startswith("     Running")]
    return GateResult(1, "接口契约测试", code == 0, code, out, findings)


def gate_dep_direction(cwd: Path, env: dict) -> GateResult:
    """门禁②：依赖方向静态检查。scripts/arch_dep_check.py（F4）。"""
    script = cwd / "scripts" / "arch_dep_check.py"
    if not script.exists():
        return GateResult(2, "依赖方向静态检查", False, 2, "", ["scripts/arch_dep_check.py 缺失（F4 交付物未合入）"])
    code, out = run(["python3", str(script)], cwd, env)
    findings = [l for l in out.splitlines() if l.strip() and (l.startswith("[") or "FAIL" in l or "->" in l)]
    return GateResult(2, "依赖方向静态检查", code == 0, code, out, findings)


def gate_naming(cwd: Path, env: dict) -> GateResult:
    """门禁④：命名规范（ADR-001）。scripts/naming_check.py。"""
    script = cwd / "scripts" / "naming_check.py"
    if not script.exists():
        return GateResult(4, "命名规范", False, 2, "", ["scripts/naming_check.py 缺失（ADR-001 落地项 2）"])
    code, out = run(["python3", str(script)], cwd, env)
    findings = [l.strip() for l in out.splitlines() if l.strip().startswith("[")]
    return GateResult(4, "命名规范", code == 0, code, out, findings)


def gate_error_catalog(cwd: Path, env: dict) -> GateResult:
    """门禁⑥：跨 crate 统一错误码表与源码一致（A3）。"""
    script = cwd / "scripts" / "generate_error_catalog.py"
    if not script.exists():
        return GateResult(6, "错误码表一致性", False, 2, "",
                          ["scripts/generate_error_catalog.py 缺失（A3 交付物未合入）"])
    code, out = run(["python3", str(script), "--check"], cwd, env)
    findings = [l.strip() for l in out.splitlines() if l.strip().startswith("[")]
    return GateResult(6, "错误码表一致性", code == 0, code, out, findings)


def gate_independent_build(cwd: Path, env: dict, modules: tuple[str, ...]) -> GateResult:
    """门禁③：单模块可独立构建与独立测试。逐模块 build + test。"""
    failures: list[str] = []
    lines: list[str] = []
    ok_all = True
    for m in modules:
        bcmd = ["cargo", "build", "-p", m, "--offline", "--locked"]
        bcode, bout = run(bcmd, cwd, env)
        lines.append(f"$ {' '.join(bcmd)}  -> exit {bcode}")
        if bcode != 0:
            ok_all = False
            failures.append(f"[{m}] build 失败：{bout.strip().splitlines()[-1] if bout.strip() else '无输出'}")
            lines.append(bout)
            continue
        tcmd = ["cargo", "test", "-p", m, "--offline", "--locked"]
        tcode, tout = run(tcmd, cwd, env)
        lines.append(f"$ {' '.join(tcmd)}  -> exit {tcode}")
        if tcode != 0:
            ok_all = False
            failures.append(f"[{m}] test 失败：{tout.strip().splitlines()[-1] if tout.strip() else '无输出'}")
            lines.append(tout)
    return GateResult(3, "单模块独立构建与测试", ok_all, 0 if ok_all else 1, "\n".join(lines), failures)


def gate_doc_ia(cwd: Path, env: dict, files: tuple[str, ...]) -> GateResult:
    """门禁⑤：文档结构规范（IA 十四条）。scripts/rip_doc_ia_check.py（#18）。

    子进程用 sys.executable 而非写死 python3，避免被不同解释器/虚拟环境带偏。
    上游退出码语义是「不通过条数」，此处只把 0 当作通过，其余一律失败。
    """
    name = "文档结构规范（IA 十四条）"
    script = cwd / "scripts" / "rip_doc_ia_check.py"
    if not script.exists():
        return GateResult(5, name, False, 2, "", ["scripts/rip_doc_ia_check.py 缺失（#18 交付物未合入）"])

    resolved: list[Path] = []
    missing: list[str] = []
    for f in files:
        p = Path(f) if Path(f).is_absolute() else (cwd / f)
        if p.exists():
            resolved.append(p.resolve())
        else:
            missing.append(f)
    if missing:
        return GateResult(5, name, False, 2, "", [f"检查对象缺失：{m}" for m in missing])

    cmd = [sys.executable, str(script), "--json"]
    for p in resolved:
        cmd += ["--file", str(p)]
    code, out = run(cmd, cwd, env)
    if code == 0:
        return GateResult(5, name, True, 0, out, [])

    findings: list[str] = []
    try:
        payload = json.loads(out)
    except json.JSONDecodeError:
        return GateResult(5, name, False, code, out,
                          [f"上游输出非 JSON（exit {code}）：{out.strip().splitlines()[-1] if out.strip() else '空'}"])
    for r in payload.get("results", []):
        label = r["file"]
        fpath = Path(label)
        if fpath.is_absolute():
            try:
                label = str(fpath.relative_to(cwd))
            except ValueError:
                label = str(fpath)
        for c in r.get("criteria", []):
            if c.get("pass"):
                continue
            ev = "；".join(c.get("evidence", [])[:3])
            findings.append(f"{label} {c.get('criterion')} {c.get('name')} 不通过" + (f"（{ev}）" if ev else ""))
    return GateResult(5, name, False, code, out, findings)


def gate_manifest_pin(cwd: Path, env: dict) -> GateResult:
    """门禁⑦：native 清单钉值对账（A-03 / BL-03）。scripts/manifest_pin_check.py。

    为什么是硬门禁：清单里写着的 sha256 / binary_version 与实际二进制不符时，
    派发要么拒绝（哈希钉），要么静默跑在未审计的二进制上（版本钉），两种都不该
    靠人记得去查。
    """
    name = "native 清单钉值对账"
    script = cwd / "scripts" / "manifest_pin_check.py"
    if not script.exists():
        return GateResult(7, name, False, 2, "", ["scripts/manifest_pin_check.py 缺失"])

    code, out = run([sys.executable, str(script)], cwd, env)
    if code == 0:
        return GateResult(7, name, True, 0, out, [])
    findings = [ln.strip() for ln in out.splitlines() if ln.strip().startswith(("DRIFT ", "VERSION_WARN "))]
    if not findings:
        findings = [out.strip().splitlines()[-1] if out.strip() else f"exit {code}（无输出）"]
    return GateResult(7, name, False, code, out, findings[:40])


def main() -> int:
    ap = argparse.ArgumentParser(description="F6 硬门禁统一编排器（契约/依赖方向/独立构建/命名规范/文档结构/清单钉值）")
    ap.add_argument("--json", action="store_true", help="机器可读输出")
    ap.add_argument("--gate", type=int, choices=[1, 2, 3, 4, 5, 6, 7], help="只跑指定门禁（默认 1-4+6+7；5 需显式指定）")
    ap.add_argument("--with-ia", action="store_true", help="默认门禁 1-4+6+7 之外追加门禁⑤（文档结构规范）")
    ap.add_argument("--ia-files", nargs="+", default=list(DEFAULT_IA_FILES),
                    help="门禁⑤检查对象（默认三份对外交付文档）")
    ap.add_argument("--modules", nargs="+", default=list(DEFAULT_MODULES), help="门禁③覆盖的模块（默认 L1+L2 各一）")
    ap.add_argument("--target-dir", default=os.environ.get("CARGO_TARGET_DIR", ""), help="共享编译缓存目录")
    args = ap.parse_args()

    env = dict(os.environ)
    if args.target_dir:
        env["CARGO_TARGET_DIR"] = args.target_dir
    env.setdefault("CARGO_TARGET_DIR", str(REPO_ROOT / "target"))

    gates = {
        1: lambda: gate_contracts(REPO_ROOT, env),
        2: lambda: gate_dep_direction(REPO_ROOT, env),
        3: lambda: gate_independent_build(REPO_ROOT, env, tuple(args.modules)),
        4: lambda: gate_naming(REPO_ROOT, env),
        6: lambda: gate_error_catalog(REPO_ROOT, env),
        5: lambda: gate_doc_ia(REPO_ROOT, env, tuple(args.ia_files)),
        7: lambda: gate_manifest_pin(REPO_ROOT, env),
    }

    if args.gate:
        selected = [args.gate]
    else:
        selected = [1, 2, 3, 4, 6, 7] + ([5] if args.with_ia else [])
    results: list[GateResult] = []
    if {1, 3}.intersection(selected):
        cmd = ["cargo", "metadata", "--offline", "--locked", "--format-version", "1"]
        code, out = run(cmd, REPO_ROOT, env, stderr_only=True)
        if code:
            results.append(GateResult(0, "Cargo.lock 离线预检", False, code, out,
                                      [" ".join(cmd), *out.splitlines()]))
            selected = []
    for g in selected:
        results.append(gates[g]())

    all_ok = all(r.ok for r in results)
    exit_code = 0 if all_ok else 1

    if args.json:
        payload = {
            "ok": all_ok,
            "gates": [
                {
                    "gate": r.gate,
                    "name": r.name,
                    "ok": r.ok,
                    "exitCode": r.exit_code,
                    "findings": r.findings,
                }
                for r in results
            ],
        }
        print(json.dumps(payload, ensure_ascii=False, indent=2))
        return exit_code

    for r in results:
        marker = "PASS" if r.ok else "FAIL"
        print(f"[{marker}] 门禁{r.gate} {r.name}（exit {r.exit_code}）")
        if not r.ok:
            for f in r.findings[:40]:
                print(f"    {f}")
    if all_ok:
        print(f"verify_gates: OK —— {len(results)} 道门禁全部通过")
    else:
        print("verify_gates: FAIL —— 至少一道门禁失败（详见上方定位信息）")
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
