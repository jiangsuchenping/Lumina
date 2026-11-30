#!/usr/bin/env python
"""抓取应用窗口截图（DPI 正确），用于 GUI 实测取证。

为什么需要这个脚本
------------------
Windows 上用 ctypes 抓窗有个**极易误判**的坑：

- 从 **DPI-unaware** 进程调用 `GetWindowRect` / `CreateCompatibleBitmap`，
  拿到的是被系统**虚拟化过的逻辑坐标**（= 物理坐标 / dpr）；
- 而 `PrintWindow` 绘制的是窗口的**物理像素**；
- 于是位图比实际内容小 1/dpr（125% 缩放下就是小 20%），
  **截图右侧被齐刷刷切掉一条**，看上去极像"页面横向溢出 / 元素被裁切"。

阶段 4 就在这里踩过：误判「人物相册面板横向溢出」，差点去改 CSS——
其实布局完全正常，是抓图脚本自己把图裁了。
所以本脚本**第一件事**就是把自身进程设为 Per-Monitor DPI Aware。

用法
----
    python scripts/capture_window.py <窗口标题（精确匹配）> <输出 png> [--rows y1,y2,...]

输出
----
    打印窗口物理尺寸、客户区尺寸、DPI，以及若干扫描行的颜色分段，
    便于核对「元素是否真的被裁切」（比较颜色分段的起止 x 与客户区宽度）。

依赖：pillow
"""

from __future__ import annotations

import ctypes
import sys
from ctypes import wintypes

# ---- 必须最先执行：让本进程感知 Per-Monitor DPI，否则下面的坐标全是虚拟化的 ----
user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32
try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))  # PER_MONITOR_AWARE_V2
except Exception:  # pragma: no cover - 老系统回退
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        pass

WNDENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wintypes.DWORD),
        ("biWidth", wintypes.LONG),
        ("biHeight", wintypes.LONG),
        ("biPlanes", wintypes.WORD),
        ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD),
        ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", wintypes.LONG),
        ("biYPelsPerMeter", wintypes.LONG),
        ("biClrUsed", wintypes.DWORD),
        ("biClrImportant", wintypes.DWORD),
    ]


def find_window(title: str) -> list[int]:
    """按 **精确** 标题查找可见窗口（避免一次抓到多个同名窗口互相覆盖输出）。"""
    hits: list[int] = []

    def cb(hwnd, _):
        if not user32.IsWindowVisible(hwnd):
            return True
        n = user32.GetWindowTextLengthW(hwnd)
        if n:
            buf = ctypes.create_unicode_buffer(n + 1)
            user32.GetWindowTextW(hwnd, buf, n + 1)
            if buf.value == title:
                hits.append(hwnd)
        return True

    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return hits


def capture(hwnd: int):
    """用 PrintWindow + PW_RENDERFULLCONTENT 抓取窗口内容（不抢焦点）。"""
    rect = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    w, h = rect.right - rect.left, rect.bottom - rect.top
    if w <= 0 or h <= 0:
        raise RuntimeError("窗口尺寸非法")

    hdc_win = user32.GetWindowDC(hwnd)
    hdc_mem = gdi32.CreateCompatibleDC(hdc_win)
    bmp = gdi32.CreateCompatibleBitmap(hdc_win, w, h)
    gdi32.SelectObject(hdc_mem, bmp)
    ok = user32.PrintWindow(hwnd, hdc_mem, 2)  # 2 = PW_RENDERFULLCONTENT

    header = BITMAPINFOHEADER()
    header.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    header.biWidth = w
    header.biHeight = -h  # 负数 = 自上而下
    header.biPlanes = 1
    header.biBitCount = 32
    header.biCompression = 0

    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(hdc_mem, bmp, 0, h, buf, ctypes.byref(header), 0)

    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(hdc_mem)
    user32.ReleaseDC(hwnd, hdc_win)

    from PIL import Image

    return Image.frombuffer("RGB", (w, h), buf, "raw", "BGRX", 0, 1), ok


def color_runs(px, y: int, w: int, min_len: int = 6):
    """把一行像素按颜色切成连续段，用于核对元素边界。"""
    runs = []
    start = 0
    prev = px[0, y]
    for x in range(1, w):
        c = px[x, y]
        if c != prev:
            if x - start >= min_len:
                runs.append((start, x, prev))
            start, prev = x, c
    runs.append((start, w, prev))
    return [r for r in runs if r[1] - r[0] >= min_len]


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    title, out = sys.argv[1], sys.argv[2]
    rows = [60, 200, 400, 700]
    if "--rows" in sys.argv:
        rows = [int(v) for v in sys.argv[sys.argv.index("--rows") + 1].split(",")]

    hits = find_window(title)
    if not hits:
        print(f"未找到标题恰好为 {title!r} 的窗口")
        return 2
    hwnd = hits[0]

    wr = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(wr))
    cr = wintypes.RECT()
    user32.GetClientRect(hwnd, ctypes.byref(cr))
    dpi = user32.GetDpiForWindow(hwnd)
    print(
        f"hwnd={hwnd} 窗口(物理)={wr.right-wr.left}x{wr.bottom-wr.top} "
        f"客户区(物理)={cr.right-cr.left}x{cr.bottom-cr.top} dpi={dpi} "
        f"缩放={dpi/96:.2f} 屏幕原点=({wr.left},{wr.top})"
    )

    img, ok = capture(hwnd)
    img.save(out)
    print(f"PrintWindow={ok} 已保存 {out} {img.size}")

    px = img.load()
    w, h = img.size
    for y in rows:
        if not (0 <= y < h):
            continue
        print(f"--- y={y} 颜色段 ---")
        for s, e, col in color_runs(px, y, w):
            print(f"  x=[{s},{e}) 宽{e-s} {col}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
