r"""確認每個地方的圖示都是同一套（tools\make_icon.py 產的）。結束碼 0＝全部一致。

    <office venv>\python.exe tools\check_icons.py [exe ...]

1. assets\ 與 android\…\res\ 的每張圖示，跟 make_icon.py 現在畫出來的逐像素相同（--check）。
2. Android 自適應圖示的前景與 assets\icon-foreground-432.png 位元組相同。
3. 給了 exe（meme-gui.exe、meme.exe）就讀它的 PE 資源段：要有 RT_GROUP_ICON，
   而且每個 RT_ICON 的位元組等於 assets\icon.ico 裡同一格的影像。不靠 pefile，自己讀資源目錄。
"""
from __future__ import annotations

import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ICO = ROOT / "assets" / "icon.ico"
FOREGROUND = ROOT / "assets" / "icon-foreground-432.png"
ANDROID_FOREGROUND = ROOT / "android" / "app" / "src" / "main" / "res" / "drawable-nodpi" / "ic_launcher_foreground.png"
RT_ICON = 3
RT_GROUP_ICON = 14


def ico_images(data: bytes) -> list[tuple[int, int, bytes]]:
    """(寬, 高, 影像位元組)；寬高 0 代表 256。"""
    _, kind, count = struct.unpack_from("<HHH", data, 0)
    assert kind == 1, "不是 .ico"
    out = []
    for i in range(count):
        w, h, _, _, _, _, size, offset = struct.unpack_from("<BBBBHHII", data, 6 + 16 * i)
        out.append((w or 256, h or 256, data[offset : offset + size]))
    return out


class Pe:
    def __init__(self, data: bytes):
        self.data = data
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        assert data[pe : pe + 4] == b"PE\0\0", "不是 PE 檔"
        nsections, = struct.unpack_from("<H", data, pe + 6)
        opt_size, = struct.unpack_from("<H", data, pe + 20)
        opt = pe + 24
        magic, = struct.unpack_from("<H", data, opt)
        dirs = opt + (112 if magic == 0x20B else 96)
        self.res_rva, _ = struct.unpack_from("<II", data, dirs + 8 * 2)
        self.sections = []
        for i in range(nsections):
            s = opt + opt_size + 40 * i
            vsize, va, raw_size, raw_ptr = struct.unpack_from("<IIII", data, s + 8)
            self.sections.append((va, max(vsize, raw_size), raw_ptr))

    def offset(self, rva: int) -> int:
        for va, size, raw in self.sections:
            if va <= rva < va + size:
                return raw + rva - va
        raise ValueError(f"RVA {rva:#x} 不在任何區段")

    def entries(self, dir_off: int) -> list[tuple[int, int]]:
        named, ids = struct.unpack_from("<HH", self.data, dir_off + 12)
        return [struct.unpack_from("<II", self.data, dir_off + 16 + 8 * i) for i in range(named + ids)]

    def resources(self, kind: int) -> dict[int, bytes]:
        """某一類資源：id → 第一個語系的位元組。"""
        if not self.res_rva:
            return {}
        base = self.offset(self.res_rva)
        out = {}
        for type_id, type_off in self.entries(base):
            if type_id != kind or not type_off & 0x80000000:
                continue
            for name_id, name_off in self.entries(base + (type_off & 0x7FFFFFFF)):
                lang = self.entries(base + (name_off & 0x7FFFFFFF))
                leaf = base + (lang[0][1] & 0x7FFFFFFF)
                rva, size = struct.unpack_from("<II", self.data, leaf)
                start = self.offset(rva)
                out[name_id] = self.data[start : start + size]
        return out


def check_exe(exe: Path, expected: list[tuple[int, int, bytes]]) -> list[str]:
    pe = Pe(exe.read_bytes())
    groups = pe.resources(RT_GROUP_ICON)
    if not groups:
        return [f"{exe.name}：沒有 RT_GROUP_ICON（檔案總管會顯示空白圖示）"]
    icons = pe.resources(RT_ICON)
    group = next(iter(groups.values()))
    _, _, count = struct.unpack_from("<HHH", group, 0)
    errors = []
    if count != len(expected):
        errors.append(f"{exe.name}：圖示群組有 {count} 格，icon.ico 有 {len(expected)} 格")
    for i in range(count):
        w, h, *_, icon_id = struct.unpack_from("<BBBBHHIH", group, 6 + 14 * i)
        size = (w or 256, h or 256)
        want = next((img for ew, eh, img in expected if (ew, eh) == size), None)
        if want is None:
            errors.append(f"{exe.name}：{size} 這格 icon.ico 沒有")
        elif icons.get(icon_id) != want:
            errors.append(f"{exe.name}：{size} 這格跟 icon.ico 不一樣")
    if not errors:
        print(f"{exe.name}：RT_GROUP_ICON {count} 格，每格位元組等於 assets\\icon.ico")
    return errors


def main() -> int:
    errors = []
    made = subprocess.run([sys.executable, str(ROOT / "tools" / "make_icon.py"), "--check"])
    if made.returncode:
        errors.append("make_icon.py --check 不過：有圖示不是從 make_icon.py 來的（重跑 make_icon.py）")
    else:
        print("assets\\ 與 android res\\ 的每張圖示都等於 make_icon.py 畫出來的")
    if FOREGROUND.read_bytes() != ANDROID_FOREGROUND.read_bytes():
        errors.append("Android 的 ic_launcher_foreground.png 跟 assets\\icon-foreground-432.png 位元組不同")
    else:
        print("Android 自適應圖示前景與 assets 位元組相同")
    expected = ico_images(ICO.read_bytes())
    for arg in sys.argv[1:]:
        errors += check_exe(Path(arg), expected)
    for e in errors:
        print("錯誤：", e)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
