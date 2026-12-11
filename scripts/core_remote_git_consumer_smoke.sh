#!/usr/bin/env bash
# 远程 Git revision 消费者验证（E10 C1）。
#
# 目的：证明「独立发布的包」能被**仓库外部**的消费者使用，而且不是靠本地 path 依赖
# 或 vendor 目录蒙过去的：
#   1. 消费者用 `git = "https://github.com/emoeem/rip-core", rev = <SHA>` 钉定一个
#      不可变的提交号（不是分支、不是 tag）；
#   2. 全新的 CARGO_HOME（空缓存，只拷一份 registry 镜像配置），从零解析依赖；
#   3. 解析完再 `cargo test --offline --locked` 重放一次——离线可重放说明 lock
#      能完整描述依赖闭包，不是「碰巧拉到了什么」。
#
# 用法：
#   scripts/core_remote_git_consumer_smoke.sh [REV] [REMOTE_URL]
#   REV 缺省 = 本仓库 HEAD；REMOTE_URL 缺省 = https://github.com/emoeem/rip-core
#
# 退出码：0 = 通过；非 0 = 失败（任何一步不满足直接退出）。
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REV="${1:-$(git -C "$REPO" rev-parse HEAD)}"
REMOTE="${2:-https://github.com/emoeem/rip-core}"

# 工作区必须在仓库内：既受沙箱允许，又不污染 $HOME。
WORK="$REPO/target/remote-git-consumer"
CARGO_HOME_DIR="$REPO/target/remote-git-cargo-home"
CONSUMER="$WORK/consumer"

rm -rf "$WORK" "$CARGO_HOME_DIR"
mkdir -p "$CONSUMER/src" "$CARGO_HOME_DIR"

# 全新 CARGO_HOME：只带 registry 镜像与 git-fetch-with-cli，不带任何已有缓存。
if [ -f "$HOME/.cargo/config.toml" ]; then
  cp "$HOME/.cargo/config.toml" "$CARGO_HOME_DIR/config.toml"
fi
export CARGO_HOME="$CARGO_HOME_DIR"

cat > "$CONSUMER/Cargo.toml" <<EOF
[workspace]

[package]
name = "rip-core-remote-consumer"
version = "0.1.0"
edition = "2021"
rust-version = "1.99"

[dependencies]
runner-contracts = { git = "$REMOTE", rev = "$REV" }
tool-state-machine = { git = "$REMOTE", rev = "$REV" }
retrieval-fusion = { git = "$REMOTE", rev = "$REV" }
EOF

cat > "$CONSUMER/src/lib.rs" <<'EOF'
//! 远程 Git revision 消费者：只用三个独立包的公共面，不引用任何本地路径。

use retrieval_fusion::FusionHit;
use runner_contracts::RunnerBudget;

/// 预算构造面：值域校验必须仍然有效（`0` 被拒）。
pub fn budget_ok() -> bool {
    RunnerBudget::try_new(1_000, 4_096).is_ok() && RunnerBudget::try_new(0, 4_096).is_err()
}

/// 状态机迁移合法性：验证纯函数面（Queued → Preparing 合法，Queued → Running 不合法）。
pub fn legal() -> bool {
    use tool_state_machine::{is_legal, RunState};
    is_legal(RunState::Queued, RunState::Preparing) && !is_legal(RunState::Queued, RunState::Running)
}

/// 融合原语的最小命中类型。
#[derive(Clone, Debug)]
pub struct Dummy {
    id: String,
    score: f32,
    text: String,
    source: String,
}

impl FusionHit for Dummy {
    fn fusion_id(&self) -> &str {
        &self.id
    }
    fn fusion_score(&self) -> f32 {
        self.score
    }
    fn set_fusion_score(&mut self, score: f32) {
        self.score = score;
    }
    fn set_fusion_source(&mut self) {
        self.source = "fused".to_string();
    }
    fn fusion_text(&self) -> &str {
        &self.text
    }
}

/// 单通道融合：分值改写成 `1/(k+rank)` 且打上来源标记。
pub fn fused() -> bool {
    let hit = Dummy {
        id: "a".into(),
        score: 0.0,
        text: "t".into(),
        source: String::new(),
    };
    let out = retrieval_fusion::reciprocal_rank_fusion(&vec![vec![hit]], 10, 60.0);
    out.len() == 1 && (out[0].fusion_score() - 1.0 / 61.0).abs() < 1e-6 && out[0].source == "fused"
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_crates_are_usable() {
        assert!(super::budget_ok());
        assert!(super::legal());
        assert!(super::fused());
    }
}
EOF

cd "$CONSUMER"

echo "== 1/3 从 $REMOTE 拉取 rev=$REV（全新 CARGO_HOME）"
cargo fetch 2>&1 | tail -3

echo "== 2/3 校验 lock 里的源确实是 git + 钉定 revision"
hits="$(grep -c "git+$REMOTE" Cargo.lock || true)"
if [ "$hits" != "3" ]; then
  echo "FAIL: Cargo.lock 里 git 源命中 $hits 处，期望 3 处（三个独立包全部走远程 git）" >&2
  exit 1
fi
if ! grep -q "rev=$REV" Cargo.lock; then
  echo "FAIL: Cargo.lock 没有钉定 rev=$REV" >&2
  exit 1
fi
if grep -q "path = \"" Cargo.lock; then
  echo "FAIL: Cargo.lock 里出现 path 源（说明偷偷退化成本地路径依赖）" >&2
  exit 1
fi
echo "OK: 3 个 git 源，rev=$REV，无 path 源"

echo "== 3/3 离线重放（--offline --locked）"
cargo test --offline --locked 2>&1 | tail -6

echo "PASS: 远程 Git revision 消费者可用（rev=$REV）"
