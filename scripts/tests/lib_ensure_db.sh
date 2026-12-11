#!/usr/bin/env bash
# 演练脚本共用的「准备一个可写基线库」。
#
# 为什么需要：`migrations/*.db` 全被 `.gitignore` 的 `*.db` 挡在仓库外，
# CI 干净检出里**一个种子库都没有**。直接 `cp migrations/dev-p4.db` 在本地
# 绿、在 CI 红，而且红得莫名其妙（报「复制基线库失败」，看着像脚本坏了）。
# R11 的 rollout_drill.sh 已经踩过同一个坑，这里是同一套处理。
#
# 用法：
#   source "$(dirname "${BASH_SOURCE[0]}")/lib_ensure_db.sh"
#   ensure_drill_db "$DB"      # 目标路径由调用方给（通常在自己建的临时目录里）
#
# 行为：
#   1. 有 `migrations/dev-p4.db` 就直接拷（本地开发机这条最快，且库里有历史
#      seed 数据，演练用的 tool 注册走真实写路径）；
#   2. 没有就按 `migrations/[0-9][0-9][0-9]_*.sql` 升序逐个 apply 建一个空库；
#   3. 两种情况都断言 `workflow_run` / `workflow_run_node` 存在——建库顺序或
#      脚本本身坏掉时立刻红，而不是等到 run 起来才报「no such table」。
ensure_drill_db() {
  local target="$1"
  local migrations_dir="${2:-migrations}"
  local seed="$migrations_dir/dev-p4.db"

  [[ -n "$target" ]] || { echo "ensure_drill_db: 缺目标路径" >&2; return 1; }
  mkdir -p "$(dirname "$target")"

  if [[ -f "$seed" ]]; then
    cp "$seed" "$target" || { echo "ensure_drill_db: 拷贝种子库失败: $seed" >&2; return 1; }
    echo "[ensure-db] 用种子库 $seed"
  else
    local n=0
    local f
    for f in $(ls "$migrations_dir"/[0-9][0-9][0-9]_*.sql 2>/dev/null | sort); do
      sqlite3 "$target" < "$f" || {
        echo "ensure_drill_db: 应用迁移失败: $f" >&2
        return 1
      }
      n=$((n + 1))
    done
    [[ $n -gt 0 ]] || { echo "ensure_drill_db: $migrations_dir 下没有 0NN_*.sql" >&2; return 1; }
    echo "[ensure-db] 无种子库，按 $n 个迁移脚本现场建库"
  fi

  local missing=""
  local t
  for t in workflow_run workflow_run_node workflow_checkpoint tool tool_run; do
    if [[ "$(sqlite3 "$target" "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='$t';")" != "1" ]]; then
      missing="$missing $t"
    fi
  done
  if [[ -n "$missing" ]]; then
    echo "ensure_drill_db: 建出来的库缺表:$missing" >&2
    return 1
  fi
  return 0
}
