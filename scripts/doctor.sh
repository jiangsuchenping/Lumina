#!/usr/bin/env bash
# Lumina 开工前自检：6 入口 + 3 junction + skill 可读 + DDL 可执行 + 工具链
# 新同事介入第一步：bash scripts/doctor.sh

set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

PASS=0
FAIL=0

ok()   { echo "  ✅ $1"; PASS=$((PASS+1)); }
bad()  { echo "  ❌ $1"; FAIL=$((FAIL+1)); }
head1() { echo ""; echo "== $1 =="; }

head1 "1. AI 工具入口文件（6 个）"
for f in AGENTS.md CLAUDE.md GEMINI.md .github/copilot-instructions.md .cursor/rules/lumina.mdc .windsurfrules; do
  [ -f "$f" ] && ok "$f" || bad "$f 缺失"
done

head1 "2. 入口指向交接班记录"
for f in AGENTS.md GEMINI.md .github/copilot-instructions.md .cursor/rules/lumina.mdc .windsurfrules; do
  grep -q "STATUS.md" "$f" 2>/dev/null && ok "$f → STATUS" || bad "$f 未引用 STATUS"
done
grep -q "@AGENTS.md" CLAUDE.md 2>/dev/null && ok "CLAUDE.md → @AGENTS.md（间接覆盖）" || bad "CLAUDE.md 未导入 AGENTS.md"

head1 "3. 技能分发（3 处 junction/symlink）"
for d in .workbuddy/skills .claude/skills .agents/skills; do
  if [ -d "$d/lumina-arch" ] && [ -r "$d/lumina-arch/SKILL.md" ]; then
    ok "$d/lumina-arch/SKILL.md 可读"
  else
    bad "$d 技能不可达（运行同步脚本）"
  fi
done

head1 "4. 源资产"
for f in .ai/skills/lumina-arch/SKILL.md .ai/memory/MEMORY.md STATUS.md docs/Lumina-技术评审与修订方案.md; do
  [ -f "$f" ] && ok "$f" || bad "$f 缺失"
done

head1 "5. 迁移脚本与单测"
if [ -f migrations/0001_init.sql ]; then
  python -c "
import sqlite3
c=sqlite3.connect(':memory:'); c.executescript(open('migrations/0001_init.sql',encoding='utf-8').read())
n=c.execute(\"SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'\").fetchone()[0]
assert n==25, n
" 2>/dev/null && ok "DDL 可执行（25 张表）" || bad "DDL 执行失败"
else
  bad "迁移脚本缺失"
fi

if command -v python >/dev/null 2>&1; then
  python -m unittest discover -s tests 2>/dev/null >/dev/null && ok "schema 单测通过" || bad "schema 单测失败"
else
  bad "python 未安装"
fi

head1 "6. 工具链"
for cmd in cargo rustc node npm python; do
  command -v "$cmd" >/dev/null 2>&1 && ok "$cmd 已安装" || bad "$cmd 缺失"
done

head1 "7. 模型资源（可选，缺失不影响编译）"
if [ -d models/cn-clip-b16 ]; then
  ok "models/cn-clip-b16 存在"
  [ -f models/cn-clip-b16/cn_clip_vision.onnx ] && ok "CN-CLIP 视觉模型" || bad "CN-CLIP 视觉模型缺失"
  [ -f models/cn-clip-b16/cn_clip_text.onnx ] && ok "CN-CLIP 文本模型" || bad "CN-CLIP 文本模型缺失"
  [ -f models/cn-clip-b16/vocab.txt ] && ok "vocab.txt" || bad "vocab.txt 缺失"
else
  bad "models/cn-clip-b16 缺失（运行 bash scripts/download-models.sh）"
fi

if [ -d models/ppocr-v5 ]; then
  ok "models/ppocr-v5 存在"
  [ -f models/ppocr-v5/ch_PP-OCRv5_det_mobile.onnx ] && ok "PP-OCRv5 检测模型" || bad "PP-OCRv5 检测模型缺失"
  [ -f models/ppocr-v5/ch_PP-OCRv5_rec_mobile.onnx ] && ok "PP-OCRv5 识别模型" || bad "PP-OCRv5 识别模型缺失"
  [ -f models/ppocr-v5/ppocrv5_dict.txt ] && ok "OCR 字典" || bad "OCR 字典缺失"
  [ -f models/ppocr-v5/onnxruntime.dll ] && ok "onnxruntime.dll (1.24.x)" || bad "onnxruntime.dll 缺失"
else
  bad "models/ppocr-v5 缺失（运行 bash scripts/download-models.sh）"
fi

# 阶段 4：人脸模型（YuNet 检测 + SFace 识别）
if [ -d models/face ]; then
  ok "models/face 存在"
  [ -f models/face/face_detection_yunet_2023mar.onnx ] && ok "YuNet 人脸检测模型" || bad "YuNet 人脸检测模型缺失"
  [ -f models/face/face_recognition_sface_2021dec.onnx ] && ok "SFace 人脸识别模型" || bad "SFace 人脸识别模型缺失"
else
  bad "models/face 缺失（运行 bash scripts/download-models.sh）"
fi

# 人脸模型 SHA256 必须与 registry 登记值一致（红线：不加载哈希不符的权重）
if command -v sha256sum >/dev/null 2>&1 && [ -f models/face/face_detection_yunet_2023mar.onnx ]; then
  DET_SHA=$(sha256sum models/face/face_detection_yunet_2023mar.onnx | cut -d' ' -f1)
  [ "$DET_SHA" = "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4" ] \
    && ok "YuNet 模型 SHA256 校验通过" || bad "YuNet 模型 SHA256 不符"
  REC_SHA=$(sha256sum models/face/face_recognition_sface_2021dec.onnx | cut -d' ' -f1)
  [ "$REC_SHA" = "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79" ] \
    && ok "SFace 模型 SHA256 校验通过" || bad "SFace 模型 SHA256 不符"
fi

# 阶段 4 E2E 测试素材（可选，缺失则跳过 E2E）
if [ -d src-tauri/tests/fixtures/faces ]; then
  ok "人脸 E2E 素材目录存在"
  [ "$(ls -1 src-tauri/tests/fixtures/faces | wc -l | tr -d ' ')" -ge 14 ] \
    && ok "人脸 E2E 素材齐全（14 个）" || bad "人脸 E2E 素材不足（运行 bash scripts/download-face-fixtures.sh）"
else
  bad "人脸 E2E 素材缺失（运行 bash scripts/download-face-fixtures.sh）"
fi

echo ""
echo "==================================="
echo "通过 $PASS 项，失败 $FAIL 项"
[ "$FAIL" -eq 0 ] && echo "✅ 开发环境就绪，可以开工" || echo "❌ 存在阻塞项，请先修复"
exit "$FAIL"
