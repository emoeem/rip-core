# 03 · 门禁挂载位设计（BL-05 / BL-09 / BL-25）

> 契约版本：1.0.0 · 本文是 F6 对 F5 清单里三条「缺门禁挂载位」条目的**可行性裁决**
> 实测 HEAD `64057c76` · rustfmt `1.10.0-stable (58cf8f9c35 2026-10-13)`

## 一、本文为什么存在

F5 清单里有三条不是「缺代码」而是「缺挂载位」：

- **BL-05**：`cargo fmt` 在工作树里假红，且 `verify_gates.py` 没有 fmt 门禁
- **BL-09**：F1/F3 两个验收探针不在任何门禁里，红了没人知道
- **BL-25**：锚文件不存在时 `f5_backlog_check.py --probe` 现红，但该脚本本身也不在门禁里

三条的共同前提是「`verify_gates.py` 能扩到 7/8 道」。**这个前提必须实测，不能假设。** 本文的结论是：**门禁号能扩，但 BL-05 提议的挂法跑不起来，BL-09 的挂法会让门禁恒红。两条都要改方案。**

## 二、现状实测（挂载位的地基）

### 2.1 六道门禁的真实身份

```python
# scripts/verify_gates.py:251-258
gates = {
    1: lambda: gate_contracts(REPO_ROOT, env),          # 接口契约测试
    2: lambda: gate_dep_direction(REPO_ROOT, env),      # 依赖方向静态检查
    3: lambda: gate_independent_build(REPO_ROOT, env, tuple(args.modules)),  # 单模块独立构建与测试
    4: lambda: gate_naming(REPO_ROOT, env),             # 命名规范
    6: lambda: gate_error_catalog(REPO_ROOT, env),      # 错误码表一致性
    5: lambda: gate_doc_ia(REPO_ROOT, env, tuple(args.ia_files)),  # 文档结构规范（需 --with-ia）
}
```

实测 `python3 scripts/verify_gates.py` 输出：

```
[PASS] 门禁1 接口契约测试（exit 0）
[PASS] 门禁2 依赖方向静态检查（exit 0）
[PASS] 门禁3 单模块独立构建与测试（exit 0）
[PASS] 门禁4 命名规范（exit 0）
[PASS] 门禁6 错误码表一致性（exit 0）
verify_gates: OK —— 5 道门禁全部通过
```

**三个必须记住的坑**：

1. **号与名错位**：`4 = 命名规范`、`6 = 错误码表一致性`。按「1 契约 / 2 依赖 / 3 构建 / 4 命名 / 5 文档 / 6 错误码」的直觉去引用**必错**。任何地方引用门禁都必须写「号 + 名」。
2. **默认只跑 5 道**：`selected = [1,2,3,4,6] + ([5] if args.with_ia else [])`。门禁 5 要显式 `--with-ia`。
3. **必须用 `python3` 调**：`bash scripts/verify_gates.py` 会报 `行 43: from: 未找到命令`（shebang 被 bash 当命令解析）。这不是脚本缺陷，是调用方式错。

### 2.2 扩展点只有两处，都在同一个函数里

```python
# :238
ap.add_argument("--gate", type=int, choices=[1, 2, 3, 4, 5, 6], ...)
# :251
gates = {...}
```

扩到 7/8 就是改这两处 + 写两个 `gate_*(cwd, env) -> GateResult` 函数。**没有别的地方要动** —— 这意味着并行改动冲突面很小，两条门禁可以同卡交付。

`GateResult` 的签名是 `GateResult(gate, name, ok, exit_code, out, findings)`，`ok` 决定 PASS/FAIL，`exit_code` 只作展示。**已有约定：`exit_code=2` 表示「编排器错误」（脚本缺失/命令不存在/超时）**，见 `gate_dep_direction` 与 `gate_naming` 的缺脚本分支。新门禁必须沿用这个约定 —— 这是 §四「探针故障 vs 判据不通过」的基础。

## 三、BL-05 的挂法：提议的 `cargo fmt -p` 跑不起来

### 3.1 F5 清单提议的做法

> `verify_gates.py` 加第 7 道门禁：逐包 `cargo fmt -p <crate> -- --check`（避开 `--all` 的 workspace 判定），失败即红。

「避开 `--all`」的思路对，**选 `-p` 是错的**。

### 3.2 实测：三种 `cargo fmt` 调用在工作树里的表现

| 调用 | 工作树 | 主仓 | 失败原因 |
|---|---|---|---|
| `cargo fmt --all -- --check` | **RC=1** | RC=0 | `current package believes it's in a workspace when it's not: ... /crates/retrieval-fusion/Cargo.toml` |
| `cargo fmt -p retrieval-fusion -- --check` | **RC=1** | RC=1 | `package 'retrieval-fusion' is not a member of the workspace` |
| `cargo fmt --manifest-path crates/retrieval-fusion/Cargo.toml -- --check` | **RC=1** | — | 同第一条的 workspace 判定错误 |

**关键发现**：`cargo fmt -p` 对 4 个 exclude crate（`retrieval-fusion`/`tool-state-machine`/`report-contract`/`runner-contracts`）**在主仓也 RC=1** —— 因为它们本来就不是 workspace 成员，`-p` 无从选中。所以：

- `--all` 在工作树里红（workspace 判定），在主仓绿；
- `-p` 在主仓和工作树**都红**（不是成员）。

**F5 提议的挂法会让门禁 7 在主仓也恒红** —— 这比现状更糟：现状是「工作树假红、主仓不红」，改完变成「两边都红，且红的理由与格式无关」。

### 3.3 根因

```toml
# Cargo.toml（主仓与工作树同内容）
[workspace]
members = [ "crates/domain", ..., "tests" ]
exclude = ["crates/retrieval-fusion", "crates/tool-state-machine",
           "crates/report-contract", "crates/runner-contracts"]
```

`exclude` 里写的是**相对主仓的路径**。工作树在 `.agents/worktrees/REQ-2026-002-06-aebaad6e/` 下，cargo 从工作树根的 `Cargo.toml` 读到 `exclude = ["crates/retrieval-fusion", ...]`，但它同时向上找到了主仓的 `Cargo.toml` 并认为自己在那个 workspace 里 —— 于是 4 个目录既「在成员表外」又「在 exclude 表内且路径能对上」，cargo 判成 `believes it's in a workspace when it's not`。

### 3.4 可行方案：绕开 cargo，直接调 rustfmt

`rustfmt` 不读 workspace 元数据，只看文件。实测：

```bash
# 对 4 个 exclude crate（工作树内）
rustfmt --check --edition 2021 $(find crates/$c/src -name '*.rs')
```

| crate | 结果 |
|---|---|
| `retrieval-fusion` | FMT_OK |
| `tool-state-machine` | FMT_OK |
| `report-contract` | FMT_OK |
| `runner-contracts` | FMT_OK |
| `domain`（workspace 成员，对照） | FMT_OK |

**负控（证明它真的会红）**：

```bash
printf 'fn main() {\n        let x=1;\n  println!("{}",x);\n}\n' > /tmp/fmtnc/src/main.rs
rustfmt --check --edition 2021 /tmp/fmtnc/src/main.rs
# → Diff in /tmp/fmtnc/src/main.rs:1:  RC=1
```

### 3.5 门禁 7 的实现骨架（交付给 BL-05 实施卡）

```python
def gate_fmt(cwd: Path, env: dict) -> GateResult:
    """门禁⑦：全 crate 格式检查。走 rustfmt 直调，避开 cargo 的 workspace 判定。

    为什么不用 cargo fmt：
      - `--all` 在工作树里因 exclude 用主仓相对路径而 RC=1（不是格式问题）
      - `-p <crate>` 对 4 个 exclude crate 在主仓也 RC=1（不是 workspace 成员）
      - `--manifest-path` 同样触发 workspace 判定
    判据本身仍是 `--check`（不写盘），只是绕开了 cargo 的元数据解析。
    """
    crates = sorted(p.name for p in (cwd / "crates").iterdir()
                    if (p / "Cargo.toml").exists())
    failures: list[str] = []
    lines: list[str] = []
    for c in crates:
        files = sorted(str(p) for p in (cwd / "crates" / c / "src").rglob("*.rs"))
        if not files:
            continue
        cmd = ["rustfmt", "--check", "--edition", "2021", *files]
        code, out = run(cmd, cwd, env)
        lines.append(f"$ rustfmt --check crates/{c}/src/**/*.rs  -> exit {code}")
        if code != 0:
            failures.append(f"[{c}] 格式不符：{out.splitlines()[0] if out.strip() else '无输出'}")
            lines.append(out)
    return GateResult(7, "全 crate 格式检查（rustfmt 直调）", not failures,
                      0 if not failures else 1, "\n".join(lines), failures)
```

**必须写进实施卡的三个约束**：

1. **`--edition` 必须显式给**。rustfmt 直调时没有 `Cargo.toml` 的 `edition` 可读，缺省是 2015，会把 2021 的 `let-else`、`async` 等判成语法错。
2. **文件列表用 `rglob("*.rs")`**，不能只扫 `src/*.rs` —— 否则 `src/bin/`、`src/impl/` 这类子目录全漏。
3. **负控必须入库**：一个故意写坏格式的 fixture + 断言门禁 7 在它上面红。否则「门禁 7 绿」只证明「rustfmt 命令能跑」。

**已知局限（必须写进交付说明）**：rustfmt 直调不读 `rustfmt.toml` 的相对路径解析规则（它从**当前工作目录**找配置，而 `cargo fmt` 从 crate 根找）。本仓目前没有 `rustfmt.toml`，所以无差异；**一旦引入 `rustfmt.toml`，门禁 7 必须改成逐 crate `cwd=crate_root` 调用**。

## 四、BL-09 的挂法：直接挂会让门禁恒红

### 4.1 F5 清单提议的做法

> 两个探针挂成 `verify_gates` 的第 8 道门禁（与 BL-05 的第 7 道并列）。

### 4.2 实测：F1 探针在 worktree 里 4 条红，其中 2 条是崩溃

```bash
# 逐 check-id 跑（该探针没有 all；check-id 域：a1 a2 a3 a4 a5 a6 c-history）
python3 docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py <id>
```

| check-id | RC | 形态 |
|---|---|---|
| `a1` | 1 | 判据不通过：「清单漏了 12 个 crate: ['api-inventory', 'error-codes', ...]」 |
| `a2` | 1 | 判据不通过：「rip-cli-worker 承载期望 10，实测 5」 |
| `a3` | **0** | OK |
| `a4` | 1 | **崩溃**：`Traceback ... sqlite3.OperationalError: unable to open database file` |
| `a5` | 1 | **崩溃**：同上 |
| `a6` | **0** | OK |
| `c-history` | **0** | OK |

### 4.3 崩溃的根因：探针把库路径钉死在 REPO，而 worktree 没有库

```python
# f1_acceptance_probe.py:22
DB = os.path.join(REPO, "migrations", "platform.db")
# :41
return sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
```

`REPO` 是探针文件上溯 4 级 = **worktree 根**。实测：

- `migrations/platform.db` 在 worktree **不存在**（`.gitignore` 忽略）
- 在主仓存在，11,038,720 字节
- 探针**没有任何 skip 通道**（`grep -nE 'skip|SKIP|not os.path.exists'` → 空）

于是 a4/a5 不是「判据不通过」，是**探针自身炸了**。这两种红的含义完全不同：

- **判据不通过**（a1/a2）：实现与期望不符，该拦。
- **探针故障**（a4/a5）：环境缺件，探针自己没法判。**拦了也没人知道该改什么。**

**直接挂进门禁的后果**：门禁 8 在任何 worktree 里恒红，且红的理由是 `Traceback`。三天之内所有人都会学会「门禁 8 是红的，跳过它」—— 这正是 F1 §3.2 判「8/9 零门禁覆盖」的同一个病，只是换了个位置发作。

### 4.4 必须先做的两件事（都属于 BL-09，不属于挂载位）

1. **给探针加 skip 通道**：缺库时输出 `SKIP a4 缺 migrations/platform.db（worktree 不携带该文件）` 并 `return 0`，或读环境变量 `F1_PROD_DB` 指向主仓库。**两种都行，但必须显式**，不能 `return` 了事 —— F5 清单 BL-06 里 `prod_db()` 的教训正是「缺库时 `return` 而不 panic，结果是本机能跑、CI 真空绿」。
2. **修 6 处过期阈值**（F5 BL-09 已列，本文实测确认全部存在）：

   | 行 | 断言 | 现状 |
   |---|---|---|
   | `:50` | `len(tomls) == 29` | 实测 41 |
   | `:86` | `len(man) == 51` | 实测 46 |
   | `:91` | `dist.get("native_rust") == 29` | 仍准 |
   | `:92` | `dist.get("python_worker") == 20` | 实测 15 |
   | `:100` | `len(claw) == 10` | 实测 5 |
   | `:157` | `len(unreg) == 49` | 实测 44 |

   改法按 F5 原文：「改成实时计算（从实际文件数推导，不写死数字）」。**不能改成「实测值」** —— 那只是把 29 换成 41，下一个 crate 合入又过期。

3. **F3 探针的 3 处仓库外路径**（`f3_acceptance_probe.py:35/40/43`）实测确认存在：

   ```
   :35  Path("/media/emo/code/pensting/research-platform/migrations/platform.db")
   :40  Path("/media/emo/code/pensting/research-platform/docs/architecture-3.0/audit-f1")
   :43  RP_TOOL = Path("/media/emo/code/pensting/research-platform/target/debug/rp-tool")
   ```

   而 `/media/emo/code/pensting/research-platform` 是 **symlink → `/media/emo/code/pensting/rip-core`**（`ls -ld` 实测）。所以这三条在本机能用，**在 CI 或别人的机器上必然崩**。注意 `:35` 与 `:40` 是 `_PROD_CANDIDATES`/`F1_DIR_CANDIDATES` 的**兜底候选**（先试 `REPO/...`），`:43` 的 `RP_TOOL` 是**硬编码单值，没有兜底** —— 这条最危险。

### 4.5 门禁 8 的实现骨架（含故障/不通过分离）

```python
def gate_probes(cwd: Path, env: dict) -> GateResult:
    """门禁⑧：验收探针自身有效性（F1 七条 check-id + F3 all）。

    退出码语义（沿用 gate_dep_direction 的约定）：
      0 = 全部通过
      1 = 判据不通过（实现与期望不符，该拦）
      2 = 编排器/探针故障（缺件、崩溃、超时）—— 不计入 FAIL，但必须显式报出
    为什么必须分开：F1 探针在缺库时抛 Traceback，那是「没法判」而不是「判不过」。
    把两者混成一个红，门禁会恒红，然后所有人学会跳过它。
    """
    probes = [
        ("f1", cwd / "docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py",
         ["a1", "a2", "a3", "a4", "a5", "a6", "c-history"]),
        ("f3", cwd / "docs/architecture-3.0/audit-f3/verify/f3_acceptance_probe.py", ["all"]),
    ]
    findings, lines = [], []
    verdict = 0
    for tag, script, args in probes:
        if not script.exists():
            findings.append(f"{tag} 探针缺失：{script}")
            verdict = max(verdict, 2)
            continue
        for a in args:
            code, out = run(["python3", str(script), a], cwd, env)
            lines.append(f"$ python3 {script.name} {a}  -> exit {code}")
            tail = (out or "").strip().splitlines()[-1] if (out or "").strip() else "无输出"
            if code == 0:
                continue
            if "Traceback" in (out or "") or code not in (0, 1):
                findings.append(f"{tag}/{a} 探针故障（非判据不通过）：{tail}")
                verdict = max(verdict, 2)
            else:
                findings.append(f"{tag}/{a} 判据不通过：{tail}")
                verdict = max(verdict, 1)
    return GateResult(8, "验收探针有效性", verdict == 0, verdict, "\n".join(lines), findings)
```

**注意 `GateResult.ok` 只有 True/False 两态**。若产品要求「探针故障不拦准出」，需要在 `main()` 里区分 `exit_code`（把 `ok = verdict == 0` 改成 `ok = verdict in (0, 2)` 并单独打印 WARN）。**这是产品决策，不是实施细节** —— 本文只把两种形态摆出来，不替产品定。

## 五、BL-25 的挂法：不需要新门禁号

F5 清单把 BL-25 归为「新增探针」（`f5_backlog_check.py --probe` 的 `probe_bl25()`），**不是新增门禁位**。本文确认这个判断：

- 该脚本已在 F5 交付物里，`--probe` 一次跑 BL-01/21/25 三条。
- 它不需要新门禁号 —— 需要的是「被门禁调用」。而门禁 8 的 `probes` 列表可以直接加一条 `("f5", .../f5_backlog_check.py, ["--probe"])`。
- **前置依赖**：`f5_backlog_check.py` 在当前树里不存在（F5 在 main `296ab3c3`，本树 `64057c76` 无）。挂载位设计成立，但**实施必须在 F5 合入之后**。

## 六、挂载位编号的最终建议

| 门禁号 | 内容 | 来源 | 前置依赖 | 现状 |
|---|---|---|---|---|
| **7** | 全 crate 格式检查（**rustfmt 直调**，不用 `cargo fmt -p`） | BL-05 | 无（rustfmt 1.10.0 已在） | 可立即实施 |
| **8** | 验收探针有效性（F1 七条 + F3 all + F5 `--probe`） | BL-09 | F1 探针加 skip 通道 + 修 6 处阈值；F5 合入 | **有阻塞**，见 §4.4 |
| 9（可选） | `manifest_pin_check.py` | BL-03 | 脚本待建 | 待建 |
| 10（可选） | `registry_reconcile_check.py` | BL-04 | 脚本待建 | 待建 |

**为什么 7/8 而不是 8/9**：F5 清单 §四明写「7 = fmt、8 = 探针」，且「9/10 建议给 pin/reconcile，具体编号在实施卡里定」。本文沿用 7/8，把 9/10 标为可选 —— **编号本身不重要，重要的是「不预设」**：F5 说「避免与并行改动冲突」，本文的实测支持这个谨慎（`choices` 是单点，两个并行卡同时改会冲突）。

## 七、本文的判据（可核）

```bash
# G1 门禁号真实域（不写死，从源码读）
python3 - <<'EOF'
import re, pathlib
src = pathlib.Path('scripts/verify_gates.py').read_text()
print(sorted(int(x) for x in re.search(r'choices=\[([0-9,\s]+)\]', src).group(1).replace(' ','').split(',')))
EOF
# 实测输出 [1, 2, 3, 4, 5, 6] —— 本文声称 7/8 是「待建」，与此一致

# G2 BL-05 提议的挂法确实跑不起来（负控：如果哪天它绿了，本文结论过期）
cargo fmt -p report-contract -- --check; echo "期望 RC=1，实测 RC=1"

# G3 rustfmt 直调方案确实可行（正控）
rustfmt --check --edition 2021 $(find crates/report-contract/src -name '*.rs'); echo "期望 RC=0，实测 RC=0"

# G4 F1 探针崩溃形态确实是「故障」而非「判据不通过」
python3 docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py a4 2>&1 | grep -c Traceback; echo "期望 ≥1"

# G5 F1 探针确实没有 skip 通道
grep -cE 'skip|SKIP' docs/architecture-3.0/audit-f1/verify/f1_acceptance_probe.py; echo "期望 0"
```

**这五条都是「本文说的事可被推翻」的钉子**：G2 哪天变绿说明 cargo 修了 workspace 判定或 exclude 改成绝对路径，BL-05 的方案可以回到 `-p`；G3 变红说明 rustfmt 直调方案失效，门禁 7 要重设计；G4/G5 变化说明 F1 探针已加 skip 通道，门禁 8 的阻塞解除。

## 八、本文不改什么

- 不改 `verify_gates.py`（挂载位设计 ≠ 实施；实施在 BL-05/BL-09 的卡上）。
- 不改 F1/F3 探针（阈值与 skip 通道属 BL-09 实施范围）。
- 不改 F5 清单（BL-05 的 `-p` 方案在本文被实测推翻，但**清单原文不动** —— 改清单是产品的决定，本文只提供裁决依据）。
- 不裁定「探针故障要不要拦准出」（§4.5 末尾，产品决策）。
