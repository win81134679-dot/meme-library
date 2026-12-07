"""把 src/*.html 的 <!--SPRITE--> 換成 src/sprite.svg，輸出到 mockup/，再把每個 .frame[data-name] 截成 PNG。

用法：python build.py [--no-shot] [頁名...]
"""
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent
SRC = ROOT / "src"
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def build(names):
    sprite = (SRC / "sprite.svg").read_text(encoding="utf-8")
    out = []
    for f in sorted(SRC.glob("*.html")):
        if names and f.stem not in names:
            continue
        html = f.read_text(encoding="utf-8")
        assert "<!--SPRITE-->" in html, f"{f.name} 缺少 <!--SPRITE-->"
        dst = ROOT / f.name
        dst.write_text(html.replace("<!--SPRITE-->", sprite), encoding="utf-8", newline="\n")
        out.append(dst)
    return out


def shoot(pages):
    from playwright.sync_api import sync_playwright

    shots = ROOT / "畫面"
    shots.mkdir(exist_ok=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=CHROME)
        page = browser.new_page(viewport={"width": 1236, "height": 900}, device_scale_factor=2)
        for html in pages:
            page.goto(html.as_uri())
            page.wait_for_timeout(300)
            frames = page.locator(".frame[data-name]")
            for i in range(frames.count()):
                fr = frames.nth(i)
                name = fr.get_attribute("data-name")
                fr.screenshot(path=str(shots / f"{name}.png"))
                print(name)
        browser.close()


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    pages = build(args)
    if "--no-shot" not in sys.argv:
        shoot(pages)
