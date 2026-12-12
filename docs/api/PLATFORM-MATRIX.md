# 平台矩阵（A3）

- 扫描范围：40 个 crate（`crates/*/src/**/*.rs` + `crates/*/tests/**/*.rs`；源文件计数见 `--json`）
- 命中平台条件分支的 crate：8 个
- 生成器：`cargo run -p api-inventory --bin rp-api -- platform --markdown <path>`

| crate | 平台轴 | 承诺面 |
| --- | --- | --- |
| context-broker | unix | 1 |
| plugin-runtime | unix | 1 |
| rtis-kit | unix | 1 |
| runtime-gateway | !target_os=linux, target_os=linux | 2 |
| tool-engine | unix | 1 |
| workflow-engine | !target_os=linux, target_os=linux | 2 |
| wsw-message | unix | 1 |
| wsw-runtime | unix | 1 |

## 逐处命中

| crate | 文件 | 轴 | 处数 |
| --- | --- | --- | --- |
| context-broker | tests/rtis_source.rs | unix | 1 |
| plugin-runtime | src/ingest/tests.rs | unix | 1 |
| rtis-kit | src/poc.rs | unix | 1 |
| rtis-kit | src/proc.rs | unix | 3 |
| runtime-gateway | tests/multi_runner_failover.rs | !target_os=linux | 1 |
| runtime-gateway | tests/multi_runner_failover.rs | target_os=linux | 1 |
| tool-engine | src/bin/rp-semgrep-guard.rs | unix | 2 |
| tool-engine | src/venv.rs | unix | 1 |
| workflow-engine | src/lease.rs | !target_os=linux | 1 |
| workflow-engine | src/lease.rs | target_os=linux | 1 |
| wsw-message | src/cas.rs | unix | 4 |
| wsw-runtime | src/scanner.rs | unix | 2 |
| wsw-runtime | tests/scanner_adapter.rs | unix | 2 |
