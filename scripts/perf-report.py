#!/usr/bin/env python
"""从 Lumina 日志聚合 [perf] 埋点，输出 P50/P95/最慢 Top10。

用法：
    python scripts/perf-report.py [日志文件] [--op 名称] [--top 10]

不指定日志文件时，自动取 %APPDATA%/com.lumina.photo/logs/ 下当天日志。
埋点格式：`... [DEBUG] [模块:行] [perf] op=<名称> elapsed_ms=<数值> [extra]`

注意：日志是纯文本取证，不是时序数据库；本脚本只做离线聚合，
      不改变日志写入路径，也不给高频路径增加额外开销。
"""
from __future__ import annotations

import os
import re
import sys
import collections
from pathlib import Path

PERF = re.compile(r"\[perf\] op=(\S+) elapsed_ms=(\d+)(?:\s+(.*))?$")


def default_log() -> Path:
    import datetime
    base = Path(os.environ.get("APPDATA", ".")) / "com.lumina.photo" / "logs"
    return base / f"lumina-{datetime.date.today():%Y-%m-%d}.log"


def parse(path: Path) -> list[tuple[str, int, str]]:
    records: list[tuple[str, int, str]] = []
    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        m = PERF.search(line)
        if m:
            records.append((m.group(1), int(m.group(2)), m.group(3) or ""))
    return records


def pct(sorted_vals: list[int], q: float) -> int:
    if not sorted_vals:
        return 0
    i = min(len(sorted_vals) - 1, int(len(sorted_vals) * q))
    return sorted_vals[i]


def main() -> int:
    args = sys.argv[1:]
    op_filter = None
    top_n = 10
    log_path = None
    i = 0
    while i < len(args):
        if args[i] == "--op" and i + 1 < len(args):
            op_filter = args[i + 1]; i += 2
        elif args[i] == "--top" and i + 1 < len(args):
            top_n = int(args[i + 1]); i += 2
        elif not args[i].startswith("--"):
            log_path = Path(args[i]); i += 1
        else:
            print(f"未知参数: {args[i]}", file=sys.stderr); return 2
    path = log_path or default_log()
    if not path.is_file():
        print(f"日志文件不存在: {path}", file=sys.stderr); return 1

    records = parse(path)
    if op_filter:
        records = [r for r in records if r[0] == op_filter]
    if not records:
        print(f"未找到 [perf] 埋点（op={op_filter or '全部'}）；确认 LUMINA_LOG_LEVEL=debug 且代码已重新构建")
        return 0

    by_op: dict[str, list[int]] = collections.defaultdict(list)
    details: list[tuple[int, str, str]] = []
    for op, ms, extra in records:
        by_op[op].append(ms)
        details.append((ms, op, extra))

    print(f"日志: {path}  共 {len(records)} 条 perf 记录")
    print()
    print(f"{'op':<22} {'count':>6} {'min':>7} {'P50':>7} {'P95':>7} {'max':>8}")
    print("-" * 62)
    for op in sorted(by_op, key=lambda k: -max(by_op[k])):
        vals = sorted(by_op[op])
        print(f"{op:<22} {len(vals):>6} {vals[0]:>6}ms {pct(vals,.5):>6}ms "
              f"{pct(vals,.95):>6}ms {vals[-1]:>7}ms")

    print()
    print(f"最慢 Top {top_n}:")
    for ms, op, extra in sorted(details, reverse=True)[:top_n]:
        print(f"  {ms:>6}ms  {op:<20} {extra[:80]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
