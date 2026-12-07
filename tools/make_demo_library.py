"""產生假梗圖當測試與截圖資料：純色或漸層底、幾個色塊、粗體白字黑描邊的中英數短句。
不用任何真的梗圖或照片。同一個 seed 在同一台機器（同一份 msjhbd.ttc、同一版 Pillow）輸出逐位元相同。

    <office venv>\\python.exe tools\\make_demo_library.py --count 200 --out out\\demo --seed 1

輸出：<out>\\demo-0001.png …，以及 <out>\\manifest.json（每張寫了哪幾行字、哪些詞，M2 量 OCR 命中率用）。
每 66 張有一張是前一張的「近似重複」（同樣內容、尺寸縮 9%），manifest 的 near_duplicate_of 記著原圖；M1 用來驗相似偵測。
不刪檔：同一個資料夾用較小的 --count 重跑，多出來的舊圖會留著，以 manifest 為準。
"""
from __future__ import annotations

import argparse
import json
import random
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

FONT = Path(r"C:\Windows\Fonts\msjhbd.ttc")
SIZES = [(640, 480), (800, 800), (600, 900), (1200, 630), (480, 640), (720, 720), (1000, 560), (540, 960)]
ZH = [
    "加班", "下班", "準時下班", "心累", "老闆", "週五", "薪水", "開會", "摸魚", "報告", "已讀不回", "收到",
    "沒問題", "我不行了", "笑死", "真的假的", "好喔", "謝謝", "颱風假", "期末考", "便當", "睡過頭", "又要改",
    "這很合理", "先不要", "等等再說", "放假", "咖啡", "電腦當機", "請假",
]
EN = ["OK", "LOL", "Monday", "deadline", "Friday", "nope", "BUG", "WiFi", "meeting", "why"]
NUM = ["2026", "100%", "3點", "第87次", "24小時", "0分", "5分鐘"]
PALETTE = [
    (0x3B, 0x6F, 0xD8), (0x14, 0xA3, 0xB8), (0xE0, 0x6C, 0x4F), (0x6A, 0x4C, 0x93), (0x2E, 0x8B, 0x57),
    (0xD4, 0xA0, 0x17), (0x8B, 0x5E, 0x3C), (0xC2, 0x3B, 0x6A), (0x44, 0x47, 0x4F), (0x1E, 0x43, 0x96),
    (0xF2, 0x8C, 0x28), (0x5E, 0xD5, 0xF0), (0x9E, 0x2A, 0x2B), (0x33, 0x66, 0x33),
]


def phrase(rng: random.Random) -> tuple[str, list[str]]:
    """一行字與它包含的詞（M2 比對 OCR 用）。"""
    kind = rng.randrange(4)
    if kind == 0:
        w = rng.choice(ZH)
        return w, [w]
    if kind == 1:
        a, b = rng.choice(ZH), rng.choice(EN)
        return f"{a} {b}", [a, b]
    if kind == 2:
        a, b = rng.choice(NUM), rng.choice(ZH)
        return f"{a}{b}", [a, b]
    a, b = rng.sample(ZH, 2)
    return f"{a}{b}", [a, b]


def spec(rng: random.Random, index: int) -> dict:
    w, h = rng.choice(SIZES)
    lines = []
    words: list[str] = []
    for _ in range(rng.choice([1, 1, 2])):
        text, ws = phrase(rng)
        lines.append(text)
        words += ws
    bg = rng.sample(PALETTE, 2)
    shapes = [
        {
            "kind": rng.choice(["ellipse", "rect"]),
            "box": sorted([rng.random(), rng.random()]) + sorted([rng.random(), rng.random()]),
            "color": rng.choice(PALETTE),
        }
        for _ in range(rng.randint(2, 5))
    ]
    return {
        "file": f"demo-{index:04d}.png",
        "width": w,
        "height": h,
        "background": {"style": rng.choice(["solid", "vertical", "diagonal"]), "colors": bg},
        "shapes": shapes,
        "lines": lines,
        "words": words,
        "anchor": rng.choice(["top", "center", "bottom"]),
        "near_duplicate_of": None,
    }


def background(s: dict) -> Image.Image:
    w, h = s["width"], s["height"]
    c1, c2 = (tuple(c) for c in s["background"]["colors"])
    style = s["background"]["style"]
    if style == "solid":
        return Image.new("RGB", (w, h), c1)
    ramp = Image.linear_gradient("L")
    mask = ramp if style == "vertical" else Image.blend(ramp, ramp.rotate(90), 0.5)
    mask = mask.resize((w, h))
    return Image.composite(Image.new("RGB", (w, h), c2), Image.new("RGB", (w, h), c1), mask)


def fit_font(draw: ImageDraw.ImageDraw, text: str, max_w: float, start: int) -> ImageFont.FreeTypeFont:
    size = start
    while size > 12:
        font = ImageFont.truetype(str(FONT), size, index=0)
        left, _, right, _ = draw.textbbox((0, 0), text, font=font, stroke_width=max(2, size // 12))
        if right - left <= max_w:
            return font
        size -= 2
    return ImageFont.truetype(str(FONT), 12, index=0)


def render(s: dict) -> Image.Image:
    img = background(s)
    w, h = img.size
    draw = ImageDraw.Draw(img)
    for sh in s["shapes"]:
        x0, x1, y0, y1 = sh["box"]
        box = [x0 * w, y0 * h, max(x1 * w, x0 * w + 8), max(y1 * h, y0 * h + 8)]
        (draw.ellipse if sh["kind"] == "ellipse" else draw.rectangle)(box, fill=tuple(sh["color"]))
    lines = s["lines"]
    slots = {1: {"top": [0.16], "center": [0.5], "bottom": [0.84]}[s["anchor"]], 2: [0.16, 0.84]}[len(lines)]
    for text, cy in zip(lines, slots):
        font = fit_font(draw, text, w * 0.9, int(min(w, h) * 0.16))
        stroke = max(2, font.size // 12)
        draw.text((w / 2, h * cy), text, font=font, fill="white", stroke_width=stroke, stroke_fill="black", anchor="mm")
    return img


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--count", type=int, default=200)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    rng = random.Random(a.seed)
    a.out.mkdir(parents=True, exist_ok=True)
    specs = []
    for i in range(1, a.count + 1):
        if i % 66 == 0 and specs:
            src = specs[-1]
            s = dict(src, file=f"demo-{i:04d}.png", near_duplicate_of=src["file"])
            s["width"], s["height"] = round(src["width"] * 0.91), round(src["height"] * 0.91)
        else:
            s = spec(rng, i)
        render(s).save(a.out / s["file"], format="PNG", optimize=False, compress_level=6)
        specs.append(s)
    manifest = {
        "seed": a.seed,
        "count": a.count,
        "font": FONT.name,
        "images": [
            {k: s[k] for k in ("file", "width", "height", "lines", "words", "near_duplicate_of")} for s in specs
        ],
    }
    (a.out / "manifest.json").write_bytes(
        (json.dumps(manifest, ensure_ascii=False, indent=1, sort_keys=True) + "\n").encode("utf-8")
    )
    print(f"寫入 {a.count} 張到 {a.out}")


if __name__ == "__main__":
    main()
