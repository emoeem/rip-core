# ERROR-CODES — 跨 crate 统一错误码表（E10 A3）

`docs/api/CONTRACT-MATRIX.md` 的「错误语义」一行曾经写着：*无跨 crate 统一错误码表*。
这一页是那条缺口的收口结果。

## 1. 码空间

```
rip.<域>.<枚举>.<变体>
```

- `域`：crate 的短名（`domain` / `db` / `tool` / `wsw-rt` …），登记在
  `scripts/generate_error_catalog.py` 的 `AREA` 表里；未登记的 crate 目录名会原样兜底，
  带下划线即判违规——**新增 crate 必须显式登记域**。
- `枚举` / `变体`：源码里 `pub enum XxxError { Variant }` 的标识符转 snake_case。

三条硬规则：

1. **码是稳定标识**。一个变体一个码，永不复用、永不改义。
2. **新增变体 = 新增码**；删除变体 = 该码从表里消失（由门禁逼你确认这是有意的）。
3. **真源是源码**。码表是生成物，手改会被门禁⑥打回。

## 2. 八个处理类别

把几十种叫法（`NotFound` / `UnknownNode` / `Missing` / `UnknownUri` …）归一成八类，
给「调用方该怎么处理」一个判据：

| 类别 | 含义 | HTTP | 原样重放可能成功 |
|---|---|---|---|
| `validation` | 请求本身不合法（缺字段/类型错/超限） | 400 | 否 |
| `not_found` | 目标不存在 | 404 | 否 |
| `conflict` | 与当前状态冲突（重复/版本漂移/非法迁移） | 409 | 否（要先重读状态） |
| `permission` | 鉴权/授权/预算不足 | 403 | 否 |
| `timeout` | 超时或限流 | 504 | 是（退避后） |
| `cancelled` | 调用方自己取消的 | 499 | 否 |
| `unavailable` | 依赖不可用（IO/DB/网络/上游未就绪）——**属于故障** | 503 | 是（退避后） |
| `internal` | 实现缺陷或不变量被破坏 | 500 | 否，要报警 |

判据只在 `crates/error-codes/src/lib.rs` 里定义一次（`Class::http_status` / `Class::retryable`），
各 crate 不再各猜一套。

## 3. 当前规模（2026-12-11 实测）

```
$ cargo run --offline -q -p error-codes --bin rp-error-codes -- stats
total   248

按域: domain 53 / wsw-rt 59 / wsw-msg 19 / workflow 18 / tool 14 /
      agent 9 / db 9 / mcp 9 / quality 7 / verify 7 / intel 6 / gateway 5 /
      registry 5 / research 5 / context 4 / knowledge 4 / memory 4 /
      resource 4 / search 3 / toolreg 3 / runner 1

按类别: validation 121 / not_found 38 / conflict 24 / permission 5 /
        timeout 4 / cancelled 1 / unavailable 50 / internal 5
```

覆盖 21 个域、37 个 `pub enum *Error` 的 248 个变体（全仓扫描口径）。

## 4. 用法

```bash
# 全表（TSV：code / class / crate）
cargo run --offline -q -p error-codes --bin rp-error-codes -- list

# 按类别 / 按域过滤
cargo run --offline -q -p error-codes --bin rp-error-codes -- list --class unavailable
cargo run --offline -q -p error-codes --bin rp-error-codes -- list --area wsw-rt

# 查单条（给 --code，或 --area/--enum/--variant 三件套）
cargo run --offline -q -p error-codes --bin rp-error-codes -- \
  show rip.context.context_broker_error.workspace

# 生成文档表格
cargo run --offline -q -p error-codes --bin rp-error-codes -- markdown --area domain
```

退出码：`0` 正常 / `1` 查询无命中或码表不一致 / `2` 参数错误。
**查询无命中不打印空表也不算成功**——码表里没有 = 不是契约。

代码里用：

```rust
use error_codes::{lookup, Class};

let e = lookup("context", "context_broker_error", "workspace").expect("已登记");
assert_eq!(e.code, "rip.context.context_broker_error.workspace");
assert_eq!(e.class, Class::Validation);
assert_eq!(e.class.http_status(), 400);
```

## 5. 码表怎么维护

```bash
python3 scripts/generate_error_catalog.py          # 重新生成（改完源码后）
python3 scripts/generate_error_catalog.py --check   # 只校验，不写文件（门禁⑥ 用的就是它）
```

生成两份产物：

- `crates/error-codes/catalog/error-codes.json` —— 人读 + 工具读
- `crates/error-codes/src/generated_catalog.rs` —— 编译期静态表（`include!` 进 lib）

`--check` 不一致时非零退出并逐条列出 `[新增]` / `[多余]` / `[类别变化]` / `[文件漂移]`，
**不写任何文件**：门禁只判定，不替人改码表。

## 6. 门禁

| 门禁 | 判据 | 位置 |
|---|---|---|
| 门禁⑥ 错误码表一致性 | `generate_error_catalog.py --check` exit 0 | `scripts/verify_gates.py`（默认集） |
| 回归测试 | 7 个用例：一致性、形状、唯一性、类别封闭、篡改即红、删条即红、未登记域即红 | `scripts/tests/test_error_catalog.py` |
| CI | 上面两条都在 `.github/workflows/ci.yml` 里跑 | `ci.yml` 硬门禁 step + 门禁测试 job |

负控（已实测）：把一条记录的类别从 `unavailable` 改成 `internal` → `FAIL 2 处不一致`
（`[类别变化]` + `[文件漂移]`）；删一条码 → 报 `[多余]` 并点名缺失码；还原 → `OK`。

## 7. 本页**没有**解决的

1. **既有 crate 的错误类型没改**。本 crate 提供映射表与类别判据，不改各 crate 的
   `thiserror` 枚举——那是 37 个 crate 的改动面，收益（Display 文案更统一）不成比例。
   真正要让 `impl From<XxxError> for rip::Error` 落地，应按需逐 crate 接。
2. **类别是人工定的一次**（脚本里的 `EXACT` 表 + 关键词兜底）。新变体如果关键词猜错，
   会落到 `internal`；`--check` 不会拦这个（它只比对表与源码一致），需要在 review 时看。
3. **没有码的版本/弃用状态字段**。当前删除即消失；若将来需要「保留但不再产生」，
   要给目录加 `retiredSince` 字段并让 `--check` 认它。
