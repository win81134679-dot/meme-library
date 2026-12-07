r"""產生梗圖庫的原創圖示：藍到青的斜向漸層圓角方塊，白色對話框裡一道笑臉弧線。
不用任何現成梗圖或表情符號。幾何跟 desktop\crates\meme-gui\src\widgets.rs 的 logo() 相同（那邊 24 格，這裡 108 格）。
桌面、安裝程式、Android 用的每一張圖示都從這裡產生，不要手畫第二份。

    <office venv>\python.exe tools\make_icon.py          # 寫入下面每個檔
    <office venv>\python.exe tools\make_icon.py --check  # 不寫，只比對磁碟上的檔跟現在畫出來的一不一樣（tools\check_icons.py 會叫）

寫：assets\icon-{16,32,48,64,128,256,512}.png、icon.ico（exe 資源、安裝程式、系統匣）、icon-foreground-432.png，
    android\…\drawable-nodpi\ic_launcher_foreground.png（自適應圖示的前景，也當主題圖示的 monochrome 層），
    android\…\drawable-*dpi\ic_stat_memelib.png（通知的單色小圖示）
"""
from __future__ import annotations

import argparse
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets"
RES = ROOT / "android" / "app" / "src" / "main" / "res"
SS = 4
C1 = (0x3B, 0x6F, 0xD8)
C2 = (0x14, 0xA3, 0xB8)
WHITE = (255, 255, 255, 255)
G = 108 / 24


def gradient(size: int) -> Image.Image:
    row = Image.new("RGBA", (size * 2 - 1, 1))
    for i in range(size * 2 - 1):
        t = i / (2 * (size - 1))
        row.putpixel((i, 0), tuple(round(a + (b - a) * t) for a, b in zip(C1, C2)) + (255,))
    img = Image.new("RGBA", (size, size))
    for y in range(size):
        img.paste(row.crop((y, 0, y + size, 1)), (0, y))
    return img


def glyph(draw: ImageDraw.ImageDraw, s: float, k: float = 1.0) -> None:
    """在 108 單位的座標系畫對話框與笑臉；k 是以中心縮放（自適應圖示的前景要縮在安全區內）。"""

    def p(x: float, y: float) -> tuple[float, float]:
        return ((54 + (x * G - 54) * k) * s, (54 + (y * G - 54) * k) * s)

    w = 1.9 * G * k * s

    def dot(q: tuple[float, float]) -> None:
        draw.ellipse([q[0] - w / 2, q[1] - w / 2, q[0] + w / 2, q[1] + w / 2], fill=WHITE)

    def polyline(pts: list[tuple[float, float]]) -> None:
        for a, b in zip(pts, pts[1:]):
            draw.line([a, b], fill=WHITE, width=round(w))
            dot(b)
        dot(pts[0])

    x0, y0 = p(5.0, 5.5)
    x1, y1 = p(19.0, 16.5)
    draw.rounded_rectangle([x0, y0, x1, y1], radius=3.5 * G * k * s, outline=WHITE, width=round(w))
    polyline([p(8.5, 16.5), p(7.5, 19.8), p(12.0, 16.5)])
    n = 40
    smile = [p(12 + 4.2 * math.cos(a), 9.2 + 4.2 * math.sin(a)) for a in (0.2 * math.pi + 0.6 * math.pi * i / n for i in range(n + 1))]
    polyline(smile)


def icon(size: int) -> Image.Image:
    big = size * SS
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, big - 1, big - 1], radius=big * 30 / 108, fill=255)
    out = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    out.paste(gradient(big), (0, 0), mask)
    glyph(ImageDraw.Draw(out), big / 108)
    return out.resize((size, size), Image.LANCZOS)


def foreground(size: int = 432) -> Image.Image:
    big = size * SS
    out = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    glyph(ImageDraw.Draw(out), big / 108, k=0.62)
    return out.resize((size, size), Image.LANCZOS)


def stat_icon(size: int) -> Image.Image:
    """通知列的小圖示：只有白色字形、背景透明（Android 只看 alpha），放大一點填滿 24dp 的安全區。"""
    big = size * SS
    out = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    glyph(ImageDraw.Draw(out), big / 108, k=1.1)
    return out.resize((size, size), Image.LANCZOS)


ICO_SIZES = [16, 32, 48, 64, 128, 256]
PNG_SIZES = [16, 32, 48, 64, 128, 256, 512]
STAT_DENSITIES = {"mdpi": 24, "hdpi": 36, "xhdpi": 48, "xxhdpi": 72, "xxxhdpi": 96}


def render_all() -> dict[Path, Image.Image | list[Image.Image]]:
    """每個輸出檔 → 它的影像（.ico 是一串大小）。寫檔與 --check 都從這一份來。"""
    imgs = {s: icon(s) for s in PNG_SIZES}
    out: dict[Path, Image.Image | list[Image.Image]] = {OUT / f"icon-{s}.png": im for s, im in imgs.items()}
    out[OUT / "icon.ico"] = [imgs[s] for s in ICO_SIZES]
    fg = foreground()
    out[OUT / "icon-foreground-432.png"] = fg
    out[RES / "drawable-nodpi" / "ic_launcher_foreground.png"] = fg
    for density, px in STAT_DENSITIES.items():
        out[RES / f"drawable-{density}" / "ic_stat_memelib.png"] = stat_icon(px)
    return out


def write(path: Path, image: Image.Image | list[Image.Image]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(image, list):
        # 每個大小用各自畫的那張（16×16 也是 4 倍超取樣直接畫的，比較銳利），不讓 Pillow 從 256 縮
        image[-1].save(path, sizes=[im.size for im in image], append_images=image[:-1])
    else:
        image.save(path)


def same(path: Path, image: Image.Image | list[Image.Image]) -> bool:
    """比像素不比位元組：Pillow 換版本時 PNG 壓縮出來的位元組可能不同，畫面一樣就算一樣。"""
    if not path.is_file():
        return False
    if isinstance(image, list):
        with Image.open(path) as ico:
            sizes = sorted(ico.info.get("sizes", set()))
            if sizes != sorted(im.size for im in image):
                return False
            for im in image:
                ico.size = im.size
                if ico.convert("RGBA").tobytes() != im.tobytes():
                    return False
        return True
    with Image.open(path) as disk:
        return disk.size == image.size and disk.convert("RGBA").tobytes() == image.tobytes()


def check() -> list[Path]:
    return [p for p, im in render_all().items() if not same(p, im)]


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="不寫檔，只比對；有不一樣的就結束碼 1")
    args = ap.parse_args()
    if args.check:
        bad = check()
        for p in bad:
            print("跟 make_icon.py 畫出來的不一樣：", p.relative_to(ROOT))
        sys.exit(1 if bad else 0)
    for path, image in render_all().items():
        write(path, image)
        print("寫入", path.relative_to(ROOT))


if __name__ == "__main__":
    main()
