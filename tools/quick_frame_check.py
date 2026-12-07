"""快速面板的視窗外框檢查：用 Win32 API 直接量面板視窗本身，不截螢幕、不動滑鼠鍵盤、不碰剪貼簿。

    <office venv>\\python.exe tools\\quick_frame_check.py --gui <meme-gui.exe> --library <假圖庫> [--out <資料夾>]

對淺色、深色各開一次 `meme-gui --quick --offscreen`（面板擺在螢幕外 -20000），趁它開著時讀：
- GetWindowRect：視窗要跟面板一樣大（580×470 乘上縮放）。視窗比面板大，系統的陰影與邊框就畫在面板外面那一圈——
  使用者看到的「透明的視窗邊框」。
- DWMWA_EXTENDED_FRAME_BOUNDS：DWM 認定的可見外框要跟視窗矩形一致。
- GetClientRect＋ClientToScreen：整個視窗都是工作區（左上 (0,0)），頂端沒有 winit 留給 DWM 塗色的 1px 非工作區。
- DWMWA_WINDOW_CORNER_PREFERENCE 讀回 DWMWCP_ROUND。DWMWA_BORDER_COLOR 只能寫不能讀（讀回 E_INVALIDARG），
  改看程式自己印的 `DwmSetWindowAttribute` 結果（`border=0x00000000`＝S_OK）。
PrintWindow 不用：不透明的 OpenGL 視窗它拍不到 DWM 合成的內容（只會畫出一個傳統標題列的空框），拍了也不能當證據；
面板的內容由 `meme-gui --screenshot` 另外拍。
輸出 qf-frame.txt（每條 PASS／FAIL 與證據，最後一行是總結）。
"""
from __future__ import annotations

import argparse
import ctypes
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TITLE = "梗圖庫 快速面板"
PANEL = (580, 470)
# 只有這個分支的 meme-gui 會印這行（panel_frame.rs）；每次都要在輸出裡看到，才確定跑的是這個分支編的。
MARKER = "quick panel frame size="

WS_THICKFRAME = 0x00040000
WS_EX_CLIENTEDGE = 0x00000200
WS_EX_DLGMODALFRAME = 0x00000001
DWMWA_NCRENDERING_ENABLED = 1
DWMWA_EXTENDED_FRAME_BOUNDS = 9
DWMWA_WINDOW_CORNER_PREFERENCE = 33
DWMWA_BORDER_COLOR = 34
DWMWCP_ROUND = 2
DWMWA_COLOR_NONE = 0xFFFFFFFE

user32 = ctypes.WinDLL("user32", use_last_error=True)
dwmapi = ctypes.WinDLL("dwmapi")
user32.GetWindowLongPtrW.restype = ctypes.c_ssize_t
user32.GetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetDpiForWindow.argtypes = [wintypes.HWND]
dwmapi.DwmGetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]
dwmapi.DwmGetWindowAttribute.restype = ctypes.c_long

results: list[str] = []


def check(name: str, ok: bool, evidence: str) -> None:
    line = f"{'PASS' if ok else 'FAIL'} {name}: {evidence}"
    print(line)
    results.append(line)


def note(text: str) -> None:
    line = f"INFO {text}"
    print(line)
    results.append(line)


def rect_of(r: wintypes.RECT) -> tuple[int, int, int, int]:
    return (r.left, r.top, r.right, r.bottom)


def find_panel(pid: int) -> int | None:
    found: list[int] = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value != pid:
            return True
        buf = ctypes.create_unicode_buffer(128)
        user32.GetWindowTextW(hwnd, buf, 128)
        if buf.value == TITLE and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
            return False
        return True

    user32.EnumWindows(each, 0)
    return found[0] if found else None


def dword_attr(hwnd: int, attr: int) -> tuple[int, int]:
    v = wintypes.DWORD()
    hr = dwmapi.DwmGetWindowAttribute(hwnd, attr, ctypes.byref(v), ctypes.sizeof(v))
    return hr & 0xFFFFFFFF, v.value


def inspect(gui: Path, library: Path, theme: str) -> None:
    proc = subprocess.Popen(
        [str(gui), "--quick", "--offscreen", "--demo", "--no-server", "--library", str(library),
         "--theme", theme, "--do", "wait=4000"],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=ROOT)
    hr = border = 0
    border_read = ""
    try:
        hwnd = None
        deadline = time.time() + 30
        while hwnd is None and time.time() < deadline and proc.poll() is None:
            time.sleep(0.2)
            hwnd = find_panel(proc.pid)
        check(f"[{theme}] 找到面板視窗", hwnd is not None, f"pid={proc.pid} hwnd={hwnd}")
        if hwnd is not None:
            time.sleep(1.0)
            dpi = user32.GetDpiForWindow(hwnd)
            want = tuple(round(v * dpi / 96) for v in PANEL)
            wr, cr = wintypes.RECT(), wintypes.RECT()
            user32.GetWindowRect(hwnd, ctypes.byref(wr))
            user32.GetClientRect(hwnd, ctypes.byref(cr))
            origin = wintypes.POINT(0, 0)
            user32.ClientToScreen(hwnd, ctypes.byref(origin))
            win = rect_of(wr)
            size = (win[2] - win[0], win[3] - win[1])
            check(f"[{theme}] 視窗大小＝面板大小", size == want, f"dpi={dpi} 視窗 {size} 面板 {want}")
            ext = wintypes.RECT()
            ehr = dwmapi.DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(ext), ctypes.sizeof(ext)) & 0xFFFFFFFF
            check(f"[{theme}] DWM 可見外框＝視窗矩形", ehr == 0 and rect_of(ext) == win,
                  f"hr=0x{ehr:08X} extended={rect_of(ext)} window={win}")
            client = (cr.right - cr.left, cr.bottom - cr.top)
            offset = (origin.x - win[0], origin.y - win[1])
            check(f"[{theme}] 整個視窗都是工作區（沒有頂端 1px 非工作區）", client == size and offset == (0, 0),
                  f"工作區 {client}，工作區左上相對視窗 {offset}")
            style = user32.GetWindowLongPtrW(hwnd, -16) & 0xFFFFFFFF
            ex = user32.GetWindowLongPtrW(hwnd, -20) & 0xFFFFFFFF
            check(f"[{theme}] 樣式沒有可拉的粗框、沒有凹框",
                  not style & WS_THICKFRAME and not ex & (WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME),
                  f"style=0x{style:08X} ex=0x{ex:08X}")
            nhr, nc = dword_attr(hwnd, DWMWA_NCRENDERING_ENABLED)
            note(f"[{theme}] DWMWA_NCRENDERING_ENABLED hr=0x{nhr:08X} value={nc}（1＝DWM 照顧這個視窗的外框，系統陰影由它畫）")
            chr_, corner = dword_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE)
            check(f"[{theme}] 圓角交給 DWM（DWMWCP_ROUND）", chr_ == 0 and corner == DWMWCP_ROUND,
                  f"hr=0x{chr_:08X} value={corner}")
            hr, border = dword_attr(hwnd, DWMWA_BORDER_COLOR)
            border_read = f"讀回 hr=0x{hr:08X} value=0x{border:08X}"
    finally:
        try:
            out, _ = proc.communicate(timeout=30)
        except subprocess.TimeoutExpired:
            proc.kill()
            out, _ = proc.communicate()
    lines = [l for l in out.decode("utf-8", "replace").splitlines() if l.startswith(MARKER)]
    check(f"[{theme}] 跑的是這個分支編的 meme-gui（輸出有 {MARKER!r}）", bool(lines), lines[-1] if lines else "沒有那一行")
    if border_read:
        set_ok = bool(lines) and "border=0x00000000" in lines[-1]
        check(f"[{theme}] 沒有 DWM 邊框線（DWMWA_COLOR_NONE）", (hr == 0 and border == DWMWA_COLOR_NONE) or set_ok,
              f"{border_read}；寫入結果 {'S_OK' if set_ok else '不是 S_OK'}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--gui", required=True, type=Path)
    ap.add_argument("--library", required=True, type=Path)
    ap.add_argument("--out", type=Path, default=ROOT / "out" / "quick-fix")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    a.out.mkdir(parents=True, exist_ok=True)
    for theme in ("light", "dark"):
        inspect(a.gui, a.library, theme)
    fails = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{sum(1 for r in results if not r.startswith('INFO'))} 項，失敗 {len(fails)} 項")
    (a.out / "qf-frame.txt").write_bytes(("\n".join(results) + "\n").encode("utf-8"))
    print(results[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
