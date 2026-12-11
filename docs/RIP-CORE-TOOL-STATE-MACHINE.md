# Standalone Tool Execution State Machine

| Item | Value |
|---|---|
| Status | Implemented; standalone package and external consumer verified |
| Package | `crates/tool-state-machine` (`tool-state-machine` 0.2.0) |
| Dependencies | None |
| Workspace membership | Explicitly excluded; existing architecture baseline unchanged |
| Adapter | `tool-engine::state` maps `domain::ToolRunStatus` to the neutral lifecycle enum |

## 1. Responsibility boundary

The package owns the tool execution lifecycle vocabulary and its legal transition graph. It does not own database persistence, scheduling, runner selection, subprocess/container execution, policy decisions, cancellation transport, or result envelopes.

States: `Queued`, `WaitingForRunner`, `Preparing`, `Running`, `Succeeded`, `Failed`, `TimedOut`, `Cancelled`.

The 11 legal transitions preserve the existing TOOL-CONTRACT §3.2 table. Terminal states are absorbing. Cooperative cancellation is requestable only while `Running` or `WaitingForRunner`.

## 2. Public API

```rust
pub enum RunState { /* eight lifecycle states */ }
pub const LEGAL_TRANSITIONS: [(RunState, RunState); 11];
pub fn is_legal(from: RunState, to: RunState) -> bool;
pub fn cancel_requestable(state: RunState) -> bool;
```

No third-party dependencies are required. A consumer can use the state vocabulary and transition checks without bringing in `domain`, SQLite, tool registry, or runtime adapters.

## 3. Compatibility

`tool-engine::state::{LEGAL_TRANSITIONS, is_legal, cancel_requestable}` remains available with its original domain types. The module maps `domain::ToolRunStatus` to `tool_state_machine::RunState` and delegates decisions to the standalone package. A parity test verifies the legacy transition table has the same number of entries and every legacy pair is legal in the extracted machine.

The Engine's persistence and adapter orchestration are intentionally not moved in this batch. `Engine` still coordinates database rows, runner execution, budget, schema validation, artifact registration and envelope construction.

## 4. Verification

- Standalone package tests cover the full transition list, absorbing terminal states and cancellation requestability.
- `tool-engine` `contract_min_set` continues to cover the full legacy state machine and terminal execution paths.
- The external consumer smoke references this package from a temporary Cargo project outside the repository.
- CI explicitly formats, tests and clippies the excluded package by its own manifest.

```bash
cargo test --offline --manifest-path crates/tool-state-machine/Cargo.toml
cargo clippy --offline --manifest-path crates/tool-state-machine/Cargo.toml --all-targets -- -D warnings
```

## 5. Not yet extracted

The execution coordinator and adapter outcome normalization remain in `tool-engine`; this package is the neutral state-machine kernel, not a replacement for the full engine. A future runner port should be introduced only after a conformance suite pins timeout, cancellation, retryability, output-schema validation and artifact semantics across Python, Podman and native Rust adapters.
