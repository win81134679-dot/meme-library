"""把 main 的公開部分整理成一份快照，掃過外洩再推到公開 repo。

本機的版本歷史早期含開發筆記與本機路徑，所以公開 repo 不共用歷史：
每次發佈把 main 的檔案（扣掉 PRIVATE 清單）抄進 out\\public-repo，在那裡另外 commit、推送。

用法：
  python tools\\publish_public.py --message "v0.2.0" [--dry-run]
  第一次會在 out\\public-repo 建 git 並設 remote；之後沿用。
"""

from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PUBLIC_DIR = ROOT / "out" / "public-repo"
REMOTE = "https://github.com/win81134679-dot/meme-library.git"
BRANCH = "main"

PRIVATE = (
    "CLAUDE.md",
    "PLAN.md",
    "PROGRESS.md",
    "PROGRESS-android.md",
    "decisions.tsv",
    "PRODUCT.md",
    ".impeccable/",
)

# 公開檔案裡允許出現的已知安全字串（AWS 文件的範例金鑰、Inno Setup 翻譯檔作者的信箱）
ALLOWED = (
    "IOSFODNN7EXAMPLE",
    "noreply@anthropic.com",
    "installer/ChineseTraditional.isl",
)


def leak_patterns() -> dict[str, re.Pattern[str]]:
    project_parent = ROOT.parent.name
    user = re.escape(Path.home().name)
    return {
        "使用者路徑": re.compile(r"(?i)c:[\\/]+users[\\/]+" + user + r"\b|/c/Users/" + user + r"\b"),
        "專案資料夾": re.compile(re.escape(project_parent) + r"|Documents[\\/]TEMP"),
        "信箱": re.compile(r"[A-Za-z0-9._%+-]+@(?!users\.noreply\.github\.com)[A-Za-z0-9.-]+\.(?:com|net|org|tw)\b"),
        "金鑰形狀": re.compile(r"sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|BEGIN [A-Z ]*PRIVATE KEY"),
    }


def git(*args: str, cwd: Path, capture: bool = False) -> str:
    out = subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=capture)
    return out.stdout.decode("utf-8") if capture else ""


def tracked_public_files() -> list[str]:
    names = git("ls-files", "-z", cwd=ROOT, capture=True).split("\0")
    return [n for n in names if n and not n.startswith(PRIVATE)]


def scan(files: list[str]) -> list[str]:
    hits = []
    patterns = leak_patterns()
    for name in files:
        data = (ROOT / name).read_bytes()
        texts = [data.decode("utf-8", "replace")]
        if b"\x00" in data[:4096]:
            texts.append(data.decode("utf-16-le", "replace"))
        for label, pat in patterns.items():
            for text in texts:
                for m in pat.finditer(text):
                    if any(a in m.group(0) or a == name for a in ALLOWED):
                        continue
                    line = text.count("\n", 0, m.start()) + 1
                    hits.append(f"{label}：{name}:{line}：{m.group(0)!r}")
    return hits


def sync_tree(files: list[str]) -> None:
    for child in PUBLIC_DIR.iterdir():
        if child.name == ".git":
            continue
        if child.is_dir():
            shutil.rmtree(child)
        else:
            child.unlink()
    for name in files:
        dst = PUBLIC_DIR / name
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / name, dst)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--message", required=True, help="公開 repo 的 commit 訊息")
    ap.add_argument("--dry-run", action="store_true", help="整理並 commit 到 out\\public-repo，但不推")
    args = ap.parse_args()

    if git("status", "--porcelain", "--untracked-files=no", cwd=ROOT, capture=True).strip():
        print("main 有沒 commit 的改動，先 commit 再發佈", file=sys.stderr)
        return 2

    files = tracked_public_files()
    hits = scan(files)
    if hits:
        print("外洩掃描不過，沒有發佈：", file=sys.stderr)
        for h in hits:
            print("  " + h, file=sys.stderr)
        return 1
    print(f"外洩掃描：{len(files)} 個檔，0 筆")

    if not (PUBLIC_DIR / ".git").exists():
        PUBLIC_DIR.mkdir(parents=True, exist_ok=True)
        git("init", "-b", BRANCH, cwd=PUBLIC_DIR)
        git("config", "core.autocrlf", "false", cwd=PUBLIC_DIR)
        git("remote", "add", "origin", REMOTE, cwd=PUBLIC_DIR)
    for key in ("user.name", "user.email"):
        value = git("config", key, cwd=ROOT, capture=True).strip()
        git("config", key, value, cwd=PUBLIC_DIR)

    sync_tree(files)
    git("add", "-A", cwd=PUBLIC_DIR)
    if not git("status", "--porcelain", cwd=PUBLIC_DIR, capture=True).strip():
        print("公開快照沒有變化，不 commit")
    else:
        source = git("rev-parse", "--short", "HEAD", cwd=ROOT, capture=True).strip()
        message = f"{args.message}\n\n來源：私有開發版本 {source}\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
        subprocess.run(["git", "commit", "-q", "-F", "-"], cwd=PUBLIC_DIR, input=message.encode("utf-8"), check=True)
        print("公開快照 commit：" + git("rev-parse", "--short", "HEAD", cwd=PUBLIC_DIR, capture=True).strip())

    if args.dry_run:
        print(f"乾跑：沒有推送。快照在 {PUBLIC_DIR}")
        return 0
    git("push", "-u", "origin", BRANCH, cwd=PUBLIC_DIR)
    print(f"已推到 {REMOTE}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
