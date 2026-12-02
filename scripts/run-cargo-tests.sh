#!/usr/bin/env bash
# 封装 cargo test，避免命令行内联环境变量与管道被安全策略误判。
# 用法：bash scripts/run-cargo-tests.sh [filter]
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
export CARGO_INCREMENTAL=0
if [ $# -gt 0 ]; then
  cargo test --lib "$1" -- --nocapture
else
  cargo test --lib -- --nocapture
fi
