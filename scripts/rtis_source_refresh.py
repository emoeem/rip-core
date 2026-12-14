#!/usr/bin/env python3
"""RTIS 上游数据源刷新作业（P1-2）。

为什么需要它：knowledge.db 里 nuclei 14111 条最后更新 2026-11-02、web 451 条
最后更新 2026-11-04，过期 6 周，库里没有 last_synced，检索侧完全看不出结果
是不是旧快照。本脚本把「刷新上游快照 → 用既有打包器重建知识包 → 把
last_synced / pinned_ref 记进 k_source_sync 账本」合成一条可定时执行的命令。

写路径统一走 Rust `rtis-search` 的 `source-sync` 命令（账本实现只有
`crates/rtis-search/src/sources.rs` 一份）；打包器直接复用
`scripts/security-intel/build_*_package.py`，不自写上游解析。

用法：
  scripts/rtis_source_refresh.py check [--stale-after-days 30] [--json] [--fail-on-stale]
  scripts/rtis_source_refresh.py refresh [--only SOURCE[,SOURCE...]] [--json]
  scripts/rtis_source_refresh.py record --source SOURCE [--source-url URL]
                                        [--pinned-ref REF] [--note NOTE] [--at ISO]

数据源（与 manifests/plugins/knowledge.*.json 一一对应）：
  nuclei            projectdiscovery/nuclei-templates
  cisa-kev          cisagov/kev-data
  cve-v5            CVEProject/cvelistV5
  attack-stix       mitre-attack/attack-stix-data
  pat               swisskyrepo/PayloadsAllTheThings
  owasp-cheatsheets OWASP/CheatSheetSeries
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import urllib.request
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_DB = ROOT / "integrations" / "rtis" / "knowledge.db"
SECURITY_INTEL = ROOT / "scripts" / "security-intel"
DEFAULT_OUTPUT_DIR = ROOT / "target"
DEFAULT_CACHE_DIR = ROOT / "target" / "rtis-refresh-cache"
DEFAULT_NUCLEI_TEMPLATES_DIR = Path("/usr/share/nuclei-templates")

SOURCES = {
    "nuclei": {"url": "https://github.com/projectdiscovery/nuclei-templates"},
    "cisa-kev": {"url": "https://github.com/cisagov/kev-data"},
    "cve-v5": {"url": "https://github.com/CVEProject/cvelistV5"},
    "attack-stix": {"url": "https://github.com/mitre-attack/attack-stix-data"},
    "pat": {"url": "https://github.com/swisskyrepo/PayloadsAllTheThings"},
    "owasp-cheatsheets": {"url": "https://github.com/OWASP/CheatSheetSeries"},
}


class RefreshError(RuntimeError):
    """作业内可预期的失败：打印到 stderr，不记账。"""


@dataclass
class RefreshContext:
    db: Path
    cache_dir: Path
    output_dir: Path
    nuclei_templates_dir: Path
    search_bin: Path


def _run(cmd: list[str], *, timeout: int) -> str:
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        raise RefreshError(f"命令超时（{timeout}s）: {' '.join(cmd)}") from exc
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout or "").strip()[-400:]
        raise RefreshError(f"命令失败（exit {proc.returncode}）: {' '.join(cmd)}\n{detail}")
    return proc.stdout


def _json_out(proc: subprocess.CompletedProcess) -> dict:
    text = (proc.stdout or "").strip()
    if not text:
        detail = (proc.stderr or "").strip()[-300:]
        raise RefreshError(f"rtis-search 没有输出（exit {proc.returncode}）: {detail}")
    try:
        resp = json.loads(text)
    except json.JSONDecodeError:
        detail = (proc.stderr or text).strip()[:300]
        raise RefreshError(f"rtis-search 返回非 JSON（exit {proc.returncode}）: {detail}")
    if proc.returncode != 0 or resp.get("ok") is False:
        raise RefreshError(f"rtis-search 拒绝请求（exit {proc.returncode}）: {resp.get('error') or text[:300]}")
    return resp


def call_search(binary: Path, db: Path, request: dict) -> dict:
    proc = subprocess.run(
        [str(binary), str(db)],
        input=json.dumps(request),
        capture_output=True,
        text=True,
        timeout=900,
    )
    return _json_out(proc)


def resolve_search_bin(explicit: str | None) -> Path:
    candidates = [explicit, os.environ.get("RTIS_SEARCH_BIN"),
                  str(ROOT / "target" / "release" / "rtis-search"),
                  str(ROOT / "target" / "debug" / "rtis-search"),
                  shutil.which("rtis-search")]
    for candidate in candidates:
        if candidate and Path(candidate).is_file() and os.access(candidate, os.X_OK):
            return Path(candidate).resolve()
    raise RefreshError("找不到 rtis-search 可执行文件：先 cargo build -p rtis-search --bin rtis-search，"
                       "或用 --search-bin / RTIS_SEARCH_BIN 指定")


def remote_head(url: str) -> str:
    out = _run(["git", "ls-remote", url, "HEAD"], timeout=90)
    for line in out.splitlines():
        if line.endswith("\tHEAD"):
            sha = line.split("\t", 1)[0].strip().lower()
            if len(sha) == 40:
                return sha
    raise RefreshError(f"无法解析远端 HEAD: {url}")


def _git_refresh(checkout: Path) -> None:
    _run(["git", "-C", str(checkout), "fetch", "--depth", "1", "--no-tags", "origin"], timeout=1800)
    _run(["git", "-C", str(checkout), "reset", "--hard", "FETCH_HEAD"], timeout=300)
    _run(["git", "-C", str(checkout), "clean", "-fdx"], timeout=300)


def _git_head(checkout: Path) -> str:
    return _run(["git", "-C", str(checkout), "rev-parse", "HEAD"], timeout=60).strip().lower()


def ensure_checkout(url: str, dest: Path) -> str:
    if (dest / ".git").exists():
        _git_refresh(dest)
    else:
        dest.parent.mkdir(parents=True, exist_ok=True)
        _run(["git", "clone", "--depth", "1", "--no-tags", url, str(dest)], timeout=3600)
    return _git_head(dest)


def _download(url: str, dest: Path, *, timeout: int = 1800) -> Path:
    if dest.exists() and dest.stat().st_size > 0:
        return dest
    dest.parent.mkdir(parents=True, exist_ok=True)
    partial = dest.with_name(dest.name + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": "rip-core-rtis-refresh"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response, partial.open("wb") as handle:
            while True:
                chunk = response.read(1024 * 1024)
                if not chunk:
                    break
                handle.write(chunk)
        partial.replace(dest)
    finally:
        if partial.exists():
            partial.unlink()
    return dest


def _github_latest_release(repo: str) -> dict:
    url = f"https://api.github.com/repos/{repo}/releases/latest"
    request = urllib.request.Request(
        url,
        headers={"Accept": "application/vnd.github+json", "User-Agent": "rip-core-rtis-refresh"},
    )
    with urllib.request.urlopen(request, timeout=90) as response:
        return json.loads(response.read().decode("utf-8"))


def _parse_builder_report(text: str) -> dict:
    raw = (text or "").strip()
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        start, end = raw.find("{"), raw.rfind("}")
        if start >= 0 and end > start:
            try:
                return json.loads(raw[start:end + 1])
            except json.JSONDecodeError:
                pass
    raise RefreshError(f"打包器输出不是 JSON: {raw[:200]}")


def run_builder(script: str, args: list[str], *, timeout: int) -> dict:
    path = SECURITY_INTEL / script
    if not path.is_file():
        raise RefreshError(f"缺少打包器: {path}")
    out = _run([sys.executable, str(path), *args], timeout=timeout)
    return _parse_builder_report(out)


def _builder_note(report: dict) -> str:
    text = json.dumps(report, ensure_ascii=False, sort_keys=True)
    return text if len(text) <= 800 else text[:797] + "..."


def refresh_nuclei(ctx: RefreshContext) -> dict:
    url = SOURCES["nuclei"]["url"]
    templates = ctx.nuclei_templates_dir
    if not templates.is_dir():
        raise RefreshError(f"nuclei 模板目录不存在: {templates}")
    nuclei = shutil.which("nuclei")
    if (templates / ".git").exists():
        _git_refresh(templates)
        pinned = _git_head(templates)
    else:
        if not nuclei:
            raise RefreshError("nuclei 模板目录不是 git 仓库且本机没有 nuclei 可执行文件，无法更新")
        _run([nuclei, "-ut", "-ud", str(templates), "-silent"], timeout=1800)
        pinned = remote_head(url)
    if nuclei:
        _run([nuclei, "-validate", "-t", str(templates), "-silent"], timeout=3600)
    output = ctx.output_dir / "nuclei-metadata-package" / "knowledge.db"
    output.parent.mkdir(parents=True, exist_ok=True)
    report = run_builder(
        "build_nuclei_metadata_package.py",
        ["--source-db", str(ctx.db), "--output", str(output), "--template-root", str(templates),
         "--source-commit", pinned, "--force"],
        timeout=3600,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": _builder_note(report)}


def refresh_cisa_kev(ctx: RefreshContext) -> dict:
    url = SOURCES["cisa-kev"]["url"]
    checkout = ctx.cache_dir / "cisa-kev"
    pinned = ensure_checkout(url, checkout)
    output = ctx.output_dir / "cisa-kev-package"
    report = run_builder(
        "build_cisa_kev_package.py",
        ["--source-dir", str(checkout), "--output-dir", str(output),
         "--expected-commit", pinned, "--force"],
        timeout=900,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": _builder_note(report)}


def refresh_cve_v5(ctx: RefreshContext) -> dict:
    url = SOURCES["cve-v5"]["url"]
    pinned = remote_head(url)
    release = _github_latest_release("CVEProject/cvelistV5")
    tag = release.get("tag_name")
    assets = release.get("assets", [])
    asset = next(
        (a for a in assets if isinstance(a, dict)
         and a.get("name", "").endswith(".zip") and "all_CVEs" in a.get("name", "")),
        None,
    )
    if not tag or asset is None:
        raise RefreshError("cvelistV5 latest release 里没有 all_CVEs zip 资产")
    zip_path = _download(asset["browser_download_url"], ctx.cache_dir / "cve-v5" / asset["name"])
    output = ctx.output_dir / "cve-v5-package"
    report = run_builder(
        "build_cve_v5_package.py",
        ["--release-zip", str(zip_path), "--release-tag", tag, "--commit", pinned,
         "--output-dir", str(output), "--force"],
        timeout=7200,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": f"release={tag} {_builder_note(report)}"}


def refresh_attack_stix(ctx: RefreshContext) -> dict:
    url = SOURCES["attack-stix"]["url"]
    pinned = remote_head(url)
    name = f"enterprise-attack-{pinned[:12]}.json"
    source_file = _download(
        f"https://raw.githubusercontent.com/mitre-attack/attack-stix-data/{pinned}"
        "/enterprise-attack/enterprise-attack.json",
        ctx.cache_dir / "attack-stix" / name,
    )
    output = ctx.output_dir / "attack-stix-package"
    report = run_builder(
        "build_attack_stix_package.py",
        ["--source-file", str(source_file), "--commit", pinned,
         "--output-dir", str(output), "--force"],
        timeout=900,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": _builder_note(report)}


def refresh_pat(ctx: RefreshContext) -> dict:
    url = SOURCES["pat"]["url"]
    checkout = ctx.cache_dir / "pat"
    pinned = ensure_checkout(url, checkout)
    output = ctx.output_dir / "pat-package"
    report = run_builder(
        "build_pat_package.py",
        ["--source-dir", str(checkout), "--commit", pinned, "--output-dir", str(output), "--force"],
        timeout=900,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": _builder_note(report)}


def refresh_owasp_cheatsheets(ctx: RefreshContext) -> dict:
    url = SOURCES["owasp-cheatsheets"]["url"]
    checkout = ctx.cache_dir / "owasp-cheatsheets"
    pinned = ensure_checkout(url, checkout)
    output = ctx.output_dir / "owasp-package"
    report = run_builder(
        "build_owasp_cheatsheets_package.py",
        ["--source-dir", str(checkout), "--commit", pinned, "--output-dir", str(output), "--force"],
        timeout=900,
    )
    return {"output": str(output), "pinned_ref": pinned, "note": _builder_note(report)}


REFRESHERS = {
    "nuclei": refresh_nuclei,
    "cisa-kev": refresh_cisa_kev,
    "cve-v5": refresh_cve_v5,
    "attack-stix": refresh_attack_stix,
    "pat": refresh_pat,
    "owasp-cheatsheets": refresh_owasp_cheatsheets,
}


def cmd_check(args, search_bin: Path) -> int:
    resp = call_search(search_bin, args.db, {"cmd": "sources", "stale_after_days": args.stale_after_days})
    if args.json:
        print(json.dumps(resp, ensure_ascii=False))
    else:
        print(f"{'source':<18} {'last_synced':<24} {'age_days':>8} {'stale':<6} {'rows':>6}  pinned_ref")
        for item in resp.get("items", []):
            age = item.get("age_days")
            age_text = "-" if age is None else f"{age:.1f}"
            print(f"{item.get('source', ''):<18} {str(item.get('last_synced') or '-'):<24} "
                  f"{age_text:>8} {'yes' if item.get('stale') else 'no':<6} "
                  f"{item.get('row_count', 0):>6}  {item.get('pinned_ref') or '-'}")
        print(f"stale: {resp.get('stale_count', 0)}/{resp.get('count', 0)} "
              f"(threshold {resp.get('stale_after_days')}d)")
    if args.fail_on_stale and resp.get("stale_count", 0) > 0:
        return 1
    return 0


def cmd_record(args, search_bin: Path) -> int:
    request: dict = {"cmd": "source-sync", "source": args.source}
    if args.source_url:
        request["source_url"] = args.source_url
    if args.pinned_ref:
        request["pinned_ref"] = args.pinned_ref
    if args.note:
        request["note"] = args.note
    if args.at:
        request["last_synced"] = args.at
    resp = call_search(search_bin, args.db, request)
    print(json.dumps(resp, ensure_ascii=False))
    return 0


def cmd_refresh(args, search_bin: Path) -> int:
    selected = [s.strip() for s in args.only.split(",") if s.strip()] if args.only else list(SOURCES)
    unknown = [s for s in selected if s not in SOURCES]
    if unknown:
        raise RefreshError(f"未知来源: {', '.join(unknown)}；可选: {', '.join(SOURCES)}")
    ctx = RefreshContext(
        db=args.db.resolve(),
        cache_dir=args.cache_dir.resolve(),
        output_dir=args.output_dir.resolve(),
        nuclei_templates_dir=args.nuclei_templates_dir.resolve(),
        search_bin=search_bin,
    )
    refreshed: list[dict] = []
    failed: list[dict] = []
    for source in selected:
        try:
            result = REFRESHERS[source](ctx)
            call_search(search_bin, ctx.db, {
                "cmd": "source-sync",
                "source": source,
                "source_url": SOURCES[source]["url"],
                "pinned_ref": result.get("pinned_ref"),
                "note": result.get("note"),
            })
        except (RefreshError, OSError, subprocess.SubprocessError) as exc:
            failed.append({"source": source, "error": str(exc)})
            if not args.json:
                print(f"[FAIL] {source}: {exc}", file=sys.stderr)
            continue
        refreshed.append({"source": source, "pinned_ref": result.get("pinned_ref"), "output": result.get("output")})
        if not args.json:
            print(f"[ok] {source} pinned={result.get('pinned_ref')} output={result.get('output')}")
    summary = {"ok": not failed, "refreshed": refreshed, "failed": failed}
    if args.json:
        print(json.dumps(summary, ensure_ascii=False))
    else:
        print(f"refreshed={len(refreshed)} failed={len(failed)}")
    return 0 if not failed else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="RTIS upstream source refresh job",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--db", type=Path, default=Path(os.environ.get("RTIS_DB") or DEFAULT_DB))
    parser.add_argument("--search-bin", default=None)
    sub = parser.add_subparsers(dest="command", required=True)

    check = sub.add_parser("check", help="report source freshness from the k_source_sync ledger")
    check.add_argument("--stale-after-days", type=int, default=30)
    check.add_argument("--json", action="store_true")
    check.add_argument("--fail-on-stale", action="store_true")

    record = sub.add_parser("record", help="record a successful sync for one source")
    record.add_argument("--source", required=True)
    record.add_argument("--source-url", default=None)
    record.add_argument("--pinned-ref", default=None)
    record.add_argument("--note", default=None)
    record.add_argument("--at", default=None, help="ISO-8601 last_synced; default now")

    refresh = sub.add_parser("refresh", help="fetch upstream snapshots, rebuild packages, record syncs")
    refresh.add_argument("--only", default=None, help="comma-separated source names; default all")
    refresh.add_argument("--cache-dir", type=Path,
                         default=Path(os.environ.get("RTIS_REFRESH_CACHE") or DEFAULT_CACHE_DIR))
    refresh.add_argument("--output-dir", type=Path,
                         default=Path(os.environ.get("RTIS_PACKAGE_DIR") or DEFAULT_OUTPUT_DIR))
    refresh.add_argument("--nuclei-templates-dir", type=Path,
                         default=Path(os.environ.get("RTIS_NUCLEI_TEMPLATES_DIR") or DEFAULT_NUCLEI_TEMPLATES_DIR))
    refresh.add_argument("--json", action="store_true")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    search_bin = resolve_search_bin(args.search_bin)
    if args.command == "check":
        return cmd_check(args, search_bin)
    if args.command == "record":
        return cmd_record(args, search_bin)
    if args.command == "refresh":
        return cmd_refresh(args, search_bin)
    parser.error(f"unknown command: {args.command}")
    return 2


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except RefreshError as error:
        print(f"rtis_source_refresh: {error}", file=sys.stderr)
        raise SystemExit(1)
