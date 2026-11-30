#!/usr/bin/env bash
# 下载 Lumina 语义检索所需的模型与运行时（可抛弃衍生品，不提交 git）。
# 每个文件下载后强制校验 SHA256 —— 项目红线：不加载来源不明/哈希不符的权重。
#
# 用法：bash scripts/download-models.sh
# 输出目录：models/cn-clip-b16/（可用 LUMINA_MODELS_DIR 覆盖）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${LUMINA_MODELS_DIR:-$ROOT/models/cn-clip-b16}"
HF="https://hf-mirror.com/felixdu/chinese-clip-vit-base-patch16-onnx/resolve/main"
BASE="https://hf-mirror.com/OFA-Sys/chinese-clip-vit-base-patch16/resolve/main"

mkdir -p "$DEST"

# name | url | size(bytes) | sha256
cat <<'EOF' | while IFS='|' read -r name url size sha; do
  [ -z "$name" ] && continue
  target="$DEST/$name"
  if [ -f "$target" ] && [ "$(stat -c%s "$target" 2>/dev/null || stat -f%z "$target")" = "$size" ]; then
    actual=$(sha256sum "$target" | cut -d' ' -f1)
    if [ "$actual" = "$sha" ]; then
      echo "✓ $name 已就绪（校验通过）"
      continue
    fi
    echo "✗ $name 哈希不符，重新下载" >&2
  fi
  echo "↓ 下载 $name ..."
  curl -sSL -C - --retry 10 --retry-all-errors --retry-delay 3 -o "$target" "$url"
  actual=$(sha256sum "$target" | cut -d' ' -f1)
  if [ "$actual" != "$sha" ]; then
    echo "✗ $name SHA256 校验失败（拒绝使用）" >&2
    echo "  实际: $actual" >&2
    echo "  期望: $sha" >&2
    exit 1
  fi
  echo "✓ $name 校验通过"
done <<'MANIFEST'
cn_clip_vision.onnx|https://hf-mirror.com/felixdu/chinese-clip-vit-base-patch16-onnx/resolve/main/cn_clip_vision.onnx|345839119|980020bf226e528a202de26c6a6186df125b74c612b09cfcd797a082e046b628
cn_clip_text.onnx|https://hf-mirror.com/felixdu/chinese-clip-vit-base-patch16-onnx/resolve/main/cn_clip_text.onnx|409585120|5ddc2d8971b09acda8063048003d18cca9b587f089a1c0a4df7d35624bd0fcea
vocab.txt|https://hf-mirror.com/OFA-Sys/chinese-clip-vit-base-patch16/resolve/main/vocab.txt|109540|45bbac6b341c319adc98a532532882e91a9cefc0329aa57bac9ae761c27b291c
MANIFEST

# onnxruntime.dll：从 PyPI 1.19.0 wheel 提取（MIT，微软官方；wheel 哈希与官方一致）
DLL="$DEST/onnxruntime.dll"
DLL_SHA="7b3e0eaf555701f2676abe7c53de7cb4eef9935432c2765e2215a50b6a456cc4"
if [ -f "$DLL" ]; then
  actual=$(sha256sum "$DLL" | cut -d' ' -f1)
  if [ "$actual" = "$DLL_SHA" ]; then
    echo "✓ onnxruntime.dll 已就绪（校验通过）"
    exit 0
  fi
fi
echo "↓ 下载 onnxruntime 1.19.0 wheel 并提取 DLL ..."
WHL="$DEST/.ort-1.19.0.whl"
curl -sSL --fail --retry 3 -o "$WHL" \
  "https://pypi.tuna.tsinghua.edu.cn/packages/78/86/fd21288f9e4096d9c27bd0f221cb61719baa97d5e187549a9f0e84e386ae/onnxruntime-1.19.0-cp311-cp311-win_amd64.whl"
WHL_SHA=$(sha256sum "$WHL" | cut -d' ' -f1)
if [ "$WHL_SHA" != "9cdc8d311289a84e77722de68bd22b8adfb94eea26f4be6f9e017350faac8b18" ]; then
  echo "✗ onnxruntime wheel SHA256 不符（拒绝使用）" >&2
  exit 1
fi
python -c "
import zipfile, sys
z = zipfile.ZipFile('$WHL')
for n in ['onnxruntime/capi/onnxruntime.dll', 'onnxruntime/capi/onnxruntime_providers_shared.dll']:
    with z.open(n) as src, open('$DEST/' + n.rsplit('/',1)[1], 'wb') as dst:
        dst.write(src.read())
"
rm -f "$WHL"
actual=$(sha256sum "$DLL" | cut -d' ' -f1)
if [ "$actual" != "$DLL_SHA" ]; then
  echo "✗ onnxruntime.dll SHA256 不符（拒绝使用）" >&2
  exit 1
fi
echo "✓ onnxruntime.dll 提取并校验通过"
echo "全部就绪：$DEST"
