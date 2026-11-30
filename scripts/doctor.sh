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

echo ""
echo "==================================="
echo "通过 $PASS 项，失败 $FAIL 项"
[ "$FAIL" -eq 0 ] && echo "✅ 开发环境就绪，可以开工" || echo "❌ 存在阻塞项，请先修复"
exit "$FAIL"
