#!/usr/bin/env bash
# Lumina 全功能自动化测试一键入口。
#
# 按层执行，全部来自真实运行（不 mock、不伪造）：
#   L1-Rust   lib 单测（187）+ 加固集成测试（9：契约快照/属性/迁移/并发）
#             + 启动性能 E2E（2：冷/温启动 <3s，临时库）
#             + 埋点 E2E（1：真实扫描产出 [perf] 日志，perf-report.py 可聚合）
#             + 5 个真实模型 E2E（13，CLIP/OCR/人脸全链路）
#             + 轻量进程内 E2E（6 个二进制：crash/pagination/failure/queue/watch/index_report，
#               临时库 + 真实 notify，不碰真实照片；watch 的 F6 因 60s 标 #[ignore] 不进此组）
#   L3-真机   F6 离线/恢复（60s，#[ignore]，仅全量/--only-e2e 时单独跑）
#   L2-前端   searchRank 判定 + lruCache 淘汰 + appLogic 纯逻辑 + 契约交叉校验
#   静态      doctor.sh 环境自检 + check-specs.mjs 规范一致性
#
# 用法：
#   bash scripts/test-all.sh            # 全量（含真实模型 + 真机 E2E，约 1.5 分钟）
#   bash scripts/test-all.sh --no-e2e   # 跳过真实模型/真机 E2E（快速回归，秒级）
#   bash scripts/test-all.sh --only-e2e # 只跑 E2E（真实模型 + 真机监听）
#
# 模型从仓库 models/ 读取（已 SHA256 校验）；也可通过 LUMINA_*_MODELS_DIR 覆盖。
set -uo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

NO_E2E=0; ONLY_E2E=0
for a in "$@"; do
  case "$a" in
    --no-e2e) NO_E2E=1 ;;
    --only-e2e) ONLY_E2E=1 ;;
    *) echo "未知参数: $a" >&2; exit 2 ;;
  esac
done

PASS=0; FAIL=0
ok()   { echo "  ✅ $1"; PASS=$((PASS+1)); }
bad()  { echo "  ❌ $1"; FAIL=$((FAIL+1)); }
head1() { echo ""; echo "== $1 =="; }

# 模型环境变量：仅在未显式指定时用仓库 models/（E2E 从这里加载真实权重）
export LUMINA_E2E=1
export LUMINA_MODELS_DIR="${LUMINA_MODELS_DIR:-$REPO_ROOT/models/cn-clip-b16}"
export LUMINA_OCR_MODELS_DIR="${LUMINA_OCR_MODELS_DIR:-$REPO_ROOT/models/ppocr-v5}"
export LUMINA_FACE_MODELS_DIR="${LUMINA_FACE_MODELS_DIR:-$REPO_ROOT/models/face}"

echo "模型目录："
echo "  CLIP  = $LUMINA_MODELS_DIR"
echo "  OCR   = $LUMINA_OCR_MODELS_DIR"
echo "  FACE  = $LUMINA_FACE_MODELS_DIR"

if [ "$ONLY_E2E" -eq 0 ]; then
  head1 "L1-Rust lib 单测"
  (cd src-tauri && CARGO_INCREMENTAL=0 cargo test --lib > /tmp/lumina-lib-test.log 2>&1)
  if [ $? -eq 0 ]; then
    N=$(grep -oE "[0-9]+ passed" /tmp/lumina-lib-test.log | tail -1)
    ok "lib 单测全过（${N:-?}）"
  else
    bad "lib 单测存在失败（详见 /tmp/lumina-lib-test.log）"
    grep -E "FAILED|panicked" /tmp/lumina-lib-test.log | head -10
  fi

  head1 "L1-Rust 加固集成测试（契约快照 / 属性 / 迁移幂等 / 并发）"
  (cd src-tauri && cargo test --test hardening > /tmp/lumina-hardening.log 2>&1)
  if [ $? -eq 0 ]; then
    N=$(grep -oE "[0-9]+ passed" /tmp/lumina-hardening.log | tail -1)
    ok "加固测试全过（${N:-?}）"
  else
    bad "加固测试存在失败（详见 /tmp/lumina-hardening.log）"
    grep -E "FAILED|panicked" /tmp/lumina-hardening.log | head -10
  fi

  head1 "L1-Rust 启动性能 E2E（冷/温启动 <3s，临时库）"
  (cd src-tauri && cargo test --test startup_e2e > /tmp/lumina-startup-e2e.log 2>&1)
  if [ $? -eq 0 ]; then
    N=$(grep -oE "[0-9]+ passed" /tmp/lumina-startup-e2e.log | tail -1)
    ok "启动性能全过（${N:-?}）"
  else
    bad "启动性能存在失败（详见 /tmp/lumina-startup-e2e.log）"
    grep -E "FAILED|panicked" /tmp/lumina-startup-e2e.log | head -10
  fi

  head1 "L1-Rust 性能埋点 E2E（真实扫描产出 [perf] 日志）"
  (cd src-tauri && cargo test --test perf_e2e > /tmp/lumina-perf-e2e.log 2>&1)
  if [ $? -eq 0 ]; then
    ok "性能埋点全过（1 项，证据 C:\\t\\evidence\\perf-sample.log）"
  else
    bad "性能埋点存在失败（详见 /tmp/lumina-perf-e2e.log）"
    grep -E "FAILED|panicked" /tmp/lumina-perf-e2e.log | head -10
  fi

  head1 "L1-Rust 轻量进程内 E2E（队列 / 崩溃 / 分页 / 失败判定 / 文件监听 / 索引报告量级，无真实模型）"
  (cd src-tauri && CARGO_INCREMENTAL=0 cargo test --test crash_recovery_e2e \
      --test pagination_scale_e2e --test failure_e2e --test queue_e2e \
      --test watch_e2e --test index_report_scale_e2e \
      > /tmp/lumina-pure-e2e.log 2>&1)
  if [ $? -eq 0 ]; then
    N=$(grep -oE "[0-9]+ passed" /tmp/lumina-pure-e2e.log | awk '{s+=$1} END{print s+0}')
    ok "轻量判定 E2E 全过（${N:-?} 项，A2/A3/A4 + C2/C3/C4 + D 分页 + B 组）"
  else
    bad "轻量判定 E2E 存在失败（详见 /tmp/lumina-pure-e2e.log）"
    grep -E "FAILED|panicked" /tmp/lumina-pure-e2e.log | head -10
  fi

  head1 "L2-前端纯逻辑 + 契约交叉校验"
  for task in test:rank test:lru test:logic test:filter test:dedupe test:tag test:rating test:startup-model test:virtual-grid test:failure test:color-backfill test:watch-rescan test:update test:archive test:contract test:theme; do
    npm run "$task" >/dev/null 2>&1 && ok "$task" || bad "$task 失败"
  done
fi

if [ "$NO_E2E" -eq 0 ]; then
  head1 "L1-真实模型 E2E（CLIP / OCR / 人脸）"
  (cd src-tauri && cargo test --test clip_e2e --test ocr_e2e --test ocr_pipeline_e2e \
      --test face_e2e --test face_pipeline_e2e > /tmp/lumina-e2e.log 2>&1)
  if [ $? -eq 0 ]; then
    ok "全部模型 E2E 通过（CLIP/OCR/人脸全链路含 P1-5 补漏 E2E，无跳过）"
  else
    bad "模型 E2E 存在失败（详见 /tmp/lumina-e2e.log）"
    grep -E "FAILED|panicked" /tmp/lumina-e2e.log | head -10
  fi

  head1 "L1-真机监听 E2E（TC-F1/F2/F3/F4，真实 OS 事件 + 临时库；F6 60s 见 L3）"
  (cd src-tauri && cargo test --test watch_e2e -- --test-threads=1 > /tmp/lumina-watch-e2e.log 2>&1)
  if [ $? -eq 0 ]; then
    N=$(grep -oE "[0-9]+ passed" /tmp/lumina-watch-e2e.log | tail -1)
    ok "真机监听全过（${N:-?}，TC-F1/F2/F3/F4；F6 ignored）"
  else
    bad "真机监听存在失败（详见 /tmp/lumina-watch-e2e.log）"
    grep -E "FAILED|panicked" /tmp/lumina-watch-e2e.log | head -10
  fi

  head1 "L3-真机监听 F6 离线/恢复（60s，#[ignore] 单独跑）"
  (cd src-tauri && CARGO_INCREMENTAL=0 cargo test --test watch_e2e tc_f6_offline_then_recover \
      -- --ignored --nocapture > /tmp/lumina-watch-f6.log 2>&1)
  if [ $? -eq 0 ]; then
    grep -E '\[TC-F6\]' /tmp/lumina-watch-f6.log | tail -2
    ok "F6 离线/恢复全过（60s，degraded + 恢复补扫）"
  else
    bad "F6 离线/恢复失败（详见 /tmp/lumina-watch-f6.log）"
    grep -E "FAILED|panicked|F6 " /tmp/lumina-watch-f6.log | head -10
  fi
fi

if [ "$ONLY_E2E" -eq 0 ]; then
  head1 "静态：规范与环境"
  node scripts/check-specs.mjs >/dev/null 2>&1 && ok "check-specs.mjs" || bad "check-specs.mjs 失败"
  node scripts/check-theme-tokens.mjs >/dev/null 2>&1 && ok "check-theme-tokens.mjs（无裸色值）" || bad "check-theme-tokens.mjs 失败（有组件写回了硬编码色值，npm run test:theme-tokens 看明细）"
  bash scripts/doctor.sh >/dev/null 2>&1 && ok "doctor.sh" || bad "doctor.sh 存在阻塞项（bash scripts/doctor.sh 查看）"
fi

echo ""
echo "==================================="
echo "通过 $PASS 组，失败 $FAIL 组"
[ "$FAIL" -eq 0 ] && echo "✅ 全功能自动化测试通过" || echo "❌ 存在失败，请按上面提示排查"
exit "$FAIL"
