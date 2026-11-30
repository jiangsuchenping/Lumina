#!/usr/bin/env bash
# 下载 Lumina 语义检索、OCR 检索与人脸聚类所需的模型与运行时（可抛弃衍生品，不提交 git）。
# 每个文件下载后强制校验 SHA256 —— 项目红线：不加载来源不明/哈希不符的权重。
#
# 用法：bash scripts/download-models.sh
# 输出目录：
#   models/cn-clip-b16/  语义检索模型（CN-CLIP ViT-B/16）
#   models/ppocr-v5/     OCR 模型（PP-OCRv5 mobile det+rec+dict）+ ONNX Runtime 1.24.4
#   models/face/         人脸模型（YuNet 检测 + SFace 识别）
# 环境变量覆盖：LUMINA_MODELS_DIR（CLIP 目录）、LUMINA_OCR_MODELS_DIR（OCR 目录）、
#               LUMINA_FACE_MODELS_DIR（人脸目录）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${LUMINA_MODELS_DIR:-$ROOT/models/cn-clip-b16}"
OCR_DEST="${LUMINA_OCR_MODELS_DIR:-$ROOT/models/ppocr-v5}"
FACE_DEST="${LUMINA_FACE_MODELS_DIR:-$ROOT/models/face}"

mkdir -p "$DEST" "$OCR_DEST" "$FACE_DEST"

download() {
  # $1=目标文件 $2=URL $3=期望SHA256 $4=期望字节数 $5=描述
  local target="$1" url="$2" want_sha="$3" want_size="$4" desc="$5"
  if [ -f "$target" ]; then
    local cur_size cur_sha
    cur_size=$(stat -c%s "$target" 2>/dev/null || stat -f%z "$target")
    if [ "$cur_size" = "$want_size" ]; then
      cur_sha=$(sha256sum "$target" | cut -d' ' -f1)
      if [ "$cur_sha" = "$want_sha" ]; then
        echo "✓ $desc 已就绪（校验通过）"
        return 0
      fi
      echo "✗ $desc 哈希不符，重新下载" >&2
      rm -f "$target"
    else
      echo "✗ $desc 大小不符（$cur_size != $want_size），重新下载" >&2
      rm -f "$target"
    fi
  fi
  echo "↓ 下载 $desc ..."
  curl -sSL -C - --retry 10 --retry-all-errors --retry-delay 3 -o "$target" "$url" || {
    echo "✗ $desc 下载失败" >&2; exit 1;
  }
  local actual
  actual=$(sha256sum "$target" | cut -d' ' -f1)
  if [ "$actual" != "$want_sha" ]; then
    echo "✗ $desc SHA256 校验失败（拒绝使用）" >&2
    echo "  实际: $actual" >&2
    echo "  期望: $want_sha" >&2
    exit 1
  fi
  echo "✓ $desc 校验通过"
}

# ===== 阶段 2：CN-CLIP 语义检索（hf-mirror 镜像）=====
download "$DEST/cn_clip_vision.onnx" \
  "https://hf-mirror.com/felixdu/chinese-clip-vit-base-patch16-onnx/resolve/main/cn_clip_vision.onnx" \
  "980020bf226e528a202de26c6a6186df125b74c612b09cfcd797a082e046b628" \
  "345839119" "cn_clip_vision.onnx"

download "$DEST/cn_clip_text.onnx" \
  "https://hf-mirror.com/felixdu/chinese-clip-vit-base-patch16-onnx/resolve/main/cn_clip_text.onnx" \
  "5ddc2d8971b09acda8063048003d18cca9b587f089a1c0a4df7d35624bd0fcea" \
  "409585120" "cn_clip_text.onnx"

download "$DEST/vocab.txt" \
  "https://hf-mirror.com/OFA-Sys/chinese-clip-vit-base-patch16/resolve/main/vocab.txt" \
  "45bbac6b341c319adc98a532532882e91a9cefc0329aa57bac9ae761c27b291c" \
  "109540" "vocab.txt"

# ===== 阶段 3：PP-OCRv5 mobile OCR（ModelScope 官方模型库）=====
# 注意：rapidocr-core 锁定 ort 2.0.0-rc.15 + api-24，运行时须支持 ORT API v24，
# 因此 onnxruntime 必须用 1.24.x（1.19.0 不满足）。
OCR_BASE="https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.9.0"

download "$OCR_DEST/ch_PP-OCRv5_det_mobile.onnx" \
  "$OCR_BASE/onnx/PP-OCRv5/det/ch_PP-OCRv5_det_mobile.onnx" \
  "4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae" \
  "4819576" "ch_PP-OCRv5_det_mobile.onnx"

download "$OCR_DEST/ch_PP-OCRv5_rec_mobile.onnx" \
  "$OCR_BASE/onnx/PP-OCRv5/rec/ch_PP-OCRv5_rec_mobile.onnx" \
  "5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5" \
  "16631306" "ch_PP-OCRv5_rec_mobile.onnx"

download "$OCR_DEST/ppocrv5_dict.txt" \
  "$OCR_BASE/paddle/PP-OCRv5/rec/ch_PP-OCRv5_rec_server/ppocrv5_dict.txt" \
  "d1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b" \
  "74012" "ppocrv5_dict.txt"

# ===== ONNX Runtime 1.24.4（Microsoft 官方 PyPI wheel 提取，MIT）=====
# 进程内 ort 的动态库加载是全局单例，CLIP 与 OCR 必须共用同一份 DLL，
# 因此这里只放在 OCR 目录，由 model_registry::onnxruntime_dll 统一定位。
ORT_WHEEL_URL="https://pypi.tuna.tsinghua.edu.cn/packages/dd/59/8febe015f391aa1757fa5ba82c759ea4b6c14ef970132efb5e316665ba61/onnxruntime-1.24.4-cp311-cp311-win_amd64.whl"
ORT_WHEEL_SHA="b43b63eb24a2bc8fc77a09be67587a570967a412cccb837b6245ccb546691153"

if [ -f "$OCR_DEST/onnxruntime.dll" ] && \
   [ "$(sha256sum "$OCR_DEST/onnxruntime.dll" | cut -d' ' -f1)" = "ef720fc44a4ea48626bfe1ebd29642de20222d7f104a509ea305d9f3cb3b7850" ]; then
  echo "✓ onnxruntime.dll 1.24.4 已就绪（校验通过）"
else
  echo "↓ 下载 onnxruntime 1.24.4 wheel 并提取 DLL ..."
  WHL="$OCR_DEST/.ort-1.24.4.whl"
  curl -sSL --fail --retry 5 --retry-all-errors -o "$WHL" "$ORT_WHEEL_URL"
  WHL_SHA=$(sha256sum "$WHL" | cut -d' ' -f1)
  if [ "$WHL_SHA" != "$ORT_WHEEL_SHA" ]; then
    echo "✗ onnxruntime wheel SHA256 不符（拒绝使用）" >&2
    exit 1
  fi
  python -c "
import zipfile, sys
z = zipfile.ZipFile('$WHL')
for n in ['onnxruntime/capi/onnxruntime.dll', 'onnxruntime/capi/onnxruntime_providers_shared.dll']:
    with z.open(n) as src, open('$OCR_DEST/' + n.rsplit('/',1)[1], 'wb') as dst:
        dst.write(src.read())
"
  rm -f "$WHL"
  DLL_SHA=$(sha256sum "$OCR_DEST/onnxruntime.dll" | cut -d' ' -f1)
  if [ "$DLL_SHA" != "ef720fc44a4ea48626bfe1ebd29642de20222d7f104a509ea305d9f3cb3b7850" ]; then
    echo "✗ onnxruntime.dll SHA256 不符（拒绝使用）" >&2
    exit 1
  fi
  echo "✓ onnxruntime.dll 提取并校验通过"
fi

# ===== 阶段 4：YuNet 人脸检测 + SFace 人脸识别（OpenCV 官方模型库，Apache-2.0）=====
# 来源：HuggingFace 官方镜像 opencv/opencv_zoo（与 GitHub 仓库 LFS 指针逐字节一致）。
# 选型理由：InsightFace 的 SCRFD/ArcFace 权重带非商业限制，与项目「宽松许可证可直接使用」
# 红线冲突，故排除；YuNet/SFace 是 digiKam 8.6+ 同款组合，权重可商用。
FACE_BASE="https://huggingface.co/opencv/opencv_zoo/resolve/main/models"

download "$FACE_DEST/face_detection_yunet_2023mar.onnx" \
  "$FACE_BASE/face_detection_yunet_2023mar.onnx" \
  "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4" \
  "232589" "face_detection_yunet_2023mar.onnx"

download "$FACE_DEST/face_recognition_sface_2021dec.onnx" \
  "$FACE_BASE/face_recognition_sface_2021dec.onnx" \
  "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79" \
  "38696353" "face_recognition_sface_2021dec.onnx"

echo ""
echo "全部就绪："
echo "  语义检索: $DEST"
echo "  OCR 检索:  $OCR_DEST"
echo "  人脸聚类:  $FACE_DEST"
