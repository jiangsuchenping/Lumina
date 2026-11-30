#!/usr/bin/env bash
# 下载阶段 4 人脸聚类 E2E 测试素材（可抛弃衍生品，不提交 git）。
#
# 为什么需要单独脚本：E2E 测试要的是**真实照片**（真实人脸检测 + 真实特征提取），
# 合成人脸无法验证检测与聚类的真实效果。素材不入库，避免在仓库中存真人肖像。
#
# 素材来源与许可：
#   - ageitgey/face_recognition（MIT 许可）的 examples/knn_examples/train/*
#     与 examples/*.jpg —— 该仓库自带的公开示例照片。
#   - opencv/opencv（Apache-2.0）的 samples/data/lena.jpg、samples/data/messi5.jpg
#     —— OpenCV 官方测试素材。
#
# 用法：bash scripts/download-face-fixtures.sh
# 输出目录：src-tauri/tests/fixtures/faces/（默认）
# 环境变量：LUMINA_FACE_FIXTURES_DIR
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${LUMINA_FACE_FIXTURES_DIR:-$ROOT/src-tauri/tests/fixtures/faces}"

FR="https://raw.githubusercontent.com/ageitgey/face_recognition/master/examples"
CV="https://raw.githubusercontent.com/opencv/opencv/master/samples/data"

mkdir -p "$DEST"

fetch() {
  # $1=文件名 $2=URL $3=期望SHA256 $4=期望字节数 $5=来源说明
  local name="$1" url="$2" want_sha="$3" want_size="$4" desc="$5"
  local target="$DEST/$name"

  if [ -f "$target" ]; then
    local cur_size cur_sha
    cur_size=$(stat -c%s "$target" 2>/dev/null || stat -f%z "$target")
    if [ "$cur_size" = "$want_size" ]; then
      cur_sha=$(sha256sum "$target" | cut -d' ' -f1)
      if [ "$cur_sha" = "$want_sha" ]; then
        echo "✓ $name 已就绪（校验通过）"
        return 0
      fi
      echo "✗ $name 哈希不符，重新下载" >&2
      rm -f "$target"
    else
      echo "✗ $name 大小不符，重新下载" >&2
      rm -f "$target"
    fi
  fi

  echo "↓ 下载 $name（$desc）"
  curl -sSL --fail --retry 5 --retry-all-errors --retry-delay 2 -o "$target" "$url" || {
    echo "✗ $name 下载失败" >&2; exit 1;
  }
  local actual
  actual=$(sha256sum "$target" | cut -d' ' -f1)
  if [ "$actual" != "$want_sha" ]; then
    echo "✗ $name SHA256 校验失败（拒绝使用）" >&2
    echo "  实际: $actual" >&2
    echo "  期望: $want_sha" >&2
    rm -f "$target"
    exit 1
  fi
  echo "✓ $name 校验通过"
}

# ---- 同一人（Obama）5 张：不同来源/分辨率，用于验证「同一人聚成 1 簇」 ----
fetch "obama_a.jpg" "$FR/knn_examples/train/obama/obama.jpg" \
  "0930e3aa8cae5920329c0c8cbc6a2ab70f47b0e67b432875beaa95cbf7e741f6" 279922 "face_recognition (MIT)"
fetch "obama_b.jpg" "$FR/knn_examples/train/obama/obama2.jpg" \
  "a7efcc907375274796f39646510704aa86672d59f6d5469d69af3c85590976a6" 184455 "face_recognition (MIT)"
fetch "obama_c.jpg" "$FR/obama-240p.jpg" \
  "c2ee0d1070d2bdb9da76da876e3312bc8a07d543b6664af5390b8c3612d8cf62" 37260 "face_recognition (MIT)"
fetch "obama_d.jpg" "$FR/obama-480p.jpg" \
  "55fc3ee1c2affe97b6451af4743c200d96d94d52309ae6413e28da79dcd890c0" 102795 "face_recognition (MIT)"
fetch "obama_e.jpg" "$FR/obama-720p.jpg" \
  "4a95b996710ae9cb39971f9ee9001b670c7ab7babe53d39f10483da1d6b31453" 201671 "face_recognition (MIT)"

# ---- 其他人各 2 张：验证「不同人不应聚到一起」 ----
fetch "biden_a.jpg" "$FR/knn_examples/train/biden/biden.jpg" \
  "3c17508bb91554c637a2eabddfae790e5bb1caba93130814fc2ac50be9760c4c" 353723 "face_recognition (MIT)"
fetch "biden_b.jpg" "$FR/knn_examples/train/biden/biden2.jpg" \
  "593ae76f7fdafe582535e288751e665f0533d5c9d5dc7264db24d7e6b6ce4730" 270753 "face_recognition (MIT)"
fetch "kit_a.jpeg" "$FR/knn_examples/train/kit_harington/john1.jpeg" \
  "74872ce95f0af6366f2b58a7017b72debf6ed91c197fe7bf6a759c32ebe06543" 113744 "face_recognition (MIT)"
fetch "kit_b.jpeg" "$FR/knn_examples/train/kit_harington/john2.jpeg" \
  "c0970011d277d4772d488f60478b59fce212dabe824ce8e0c8032673ccad76ac" 69726 "face_recognition (MIT)"
fetch "rose_a.jpg" "$FR/knn_examples/train/rose_leslie/img1.jpg" \
  "0f3903bcc72a9c54ea8fb2075464fd6dc74a4fe55a09e8095ab948020b697baa" 52473 "face_recognition (MIT)"
fetch "rose_b.jpg" "$FR/knn_examples/train/rose_leslie/img2.jpg" \
  "274a9c97300ed1657faa1c293979c75013f2998ee0403c79fbbc10be67b442d2" 158300 "face_recognition (MIT)"

# ---- 多人脸图：验证一张图里能检测出多张脸 ----
fetch "two_people.jpg" "$FR/two_people.jpg" \
  "536b29cd513fb618e4d5aa79d51a279948daa804ce359463449cce5f9dc68aa7" 487722 "face_recognition (MIT)"

# ---- OpenCV 官方测试素材（Apache-2.0）----
fetch "lena.jpg" "$CV/lena.jpg" \
  "7de7ed51a1594fff247f4cae2301eceacf5313d6011e37b4a4c8733f7bb72c07" 91814 "opencv samples (Apache-2.0)"
fetch "messi5.jpg" "$CV/messi5.jpg" \
  "1d570e49654e84c7a943918537bd9e5e1ef82920152e147c834006e235be97c9" 72937 "opencv samples (Apache-2.0)"

echo ""
echo "全部就绪：$DEST"
echo "共 $(ls -1 "$DEST" | wc -l | tr -d ' ') 个测试素材"
