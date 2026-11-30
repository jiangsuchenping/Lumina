#!/usr/bin/env bash
# 将 .ai/skills 单一资产源分发到各 AI 工具目录（macOS / Linux 符号链接版）
# 幂等：已正确指向源则跳过；目标为普通目录时拒绝覆盖，保护用户数据。
# 用法：bash scripts/sync-ai-assets.sh [--dry-run]

set -euo pipefail

DRY_RUN=0
[ "${1:-}" = "--dry-run" ] && DRY_RUN=1

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SOURCE="$REPO_ROOT/.ai/skills"

if [ ! -d "$SOURCE" ]; then
  echo "错误：资产源不存在：$SOURCE" >&2
  exit 1
fi

# 规范化路径（去掉尾部斜杠）
SOURCE="${SOURCE%/}"

for rel in ".workbuddy/skills" ".claude/skills" ".agents/skills"; do
  DST="$REPO_ROOT/$rel"

  if [ -e "$DST" ] || [ -L "$DST" ]; then
    if [ -L "$DST" ]; then
      CUR="$(readlink "$DST")"
      # 相对链接转成绝对路径再比较
      case "$CUR" in
        /*) ;;
        *) CUR="$(cd "$(dirname "$DST")" && cd "$CUR" 2>/dev/null && pwd)" || CUR="" ;;
      esac
      CUR="${CUR%/}"

      if [ "$CUR" = "$SOURCE" ]; then
        echo "[跳过] $rel 已指向资产源"
        continue
      fi

      echo "[替换] $rel 当前指向 $CUR，改为 $SOURCE"
      [ "$DRY_RUN" -eq 1 ] && continue
      rm "$DST"   # 只删除链接本身，不触碰目标内容
    else
      echo "错误：$rel 是普通目录，可能含有数据。脚本不会删除或覆盖，请人工处理后重试。" >&2
      exit 1
    fi
  else
    echo "[创建] $rel -> $SOURCE"
    [ "$DRY_RUN" -eq 1 ] && continue
    mkdir -p "$(dirname "$DST")"
  fi

  ln -s "$SOURCE" "$DST"
  echo "[完成] $rel"
done

echo ""
echo "同步结束。新增或改动技能后请重开 AI 会话。"
