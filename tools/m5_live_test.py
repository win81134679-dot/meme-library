r"""M5 同步的實機驗證：真的開兩個 `meme serve` 行程（只綁 127.0.0.1），用 `meme sync` 互同步，比對 `meme dump`。

    cargo build --release -p meme-cli --bins --examples
    <office venv>\python.exe tools\m5_live_test.py --target <desktop\target>

產出（out\，不進版本庫）：m5-two-process.txt、m5-kill-resume.txt、m5-unpaired.txt、m5-bind.txt、m5-perf.txt。
各 worktree 共用 target，target\release\meme.exe 隨時會被別的分支重編蓋掉、執行中又會鎖住檔案擋到別人，
所以剛編好就把 meme.exe 與 seed_library.exe 複製到本專案的 out\m5-bin\（改名 meme-m5.exe，不進版本庫、不是 AppData／Temp），
確認它有 serve／dump 再跑。跑完把自己開的行程全部關掉，並用 tasklist 確認 meme-m5.exe 沒有殘留。
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import socket
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out"
LIVE = OUT / "m5-live"
PY = sys.executable
HOST = "127.0.0.1"


def sha_file(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


class Run:
    def __init__(self, meme: Path, seeder: Path):
        self.meme = meme
        self.seeder = seeder
        self.servers: dict[str, subprocess.Popen] = {}

    def meme_out(self, *args: str, check: bool = True) -> subprocess.CompletedProcess:
        r = subprocess.run([str(self.meme), *args], capture_output=True, text=True, encoding="utf-8")
        if check and r.returncode != 0:
            raise SystemExit(f"meme {' '.join(args)} 失敗：{r.stderr}")
        return r

    def seed(self, lib: Path, images: Path | None, changes: int, seed: int) -> str:
        args = [str(self.seeder), "--library", str(lib), "--changes", str(changes), "--seed", str(seed)]
        if images:
            args += ["--images", str(images)]
        r = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", check=True)
        return r.stdout.strip()

    def serve(self, name: str, lib: Path, port: int) -> str:
        log = open(LIVE / f"{name}.log", "w", encoding="utf-8")
        p = subprocess.Popen([str(self.meme), "serve", "--library", str(lib), "--bind", HOST, "--port", str(port)],
                             stdout=log, stderr=subprocess.STDOUT)
        self.servers[name] = p
        url = f"http://{HOST}:{port}"
        for _ in range(100):
            try:
                urllib.request.urlopen(url + "/status", timeout=1).read()
                return url
            except (urllib.error.URLError, ConnectionError):
                time.sleep(0.05)
        raise SystemExit(f"{name} 沒有起來，看 {LIVE / (name + '.log')}")

    def stop(self, name: str) -> None:
        p = self.servers.pop(name)
        p.kill()
        p.wait()

    def stop_all(self) -> None:
        for name in list(self.servers):
            self.stop(name)

    def pair(self, client: Path, server_lib: Path, url: str) -> str:
        pin = self.meme_out("pair-pin", "--library", str(server_lib)).stdout.strip()
        return self.meme_out("pair", "--library", str(client), "--peer", url, "--pin", pin).stdout.strip()

    def sync(self, lib: Path, url: str, token: str) -> tuple[str, float]:
        t0 = time.perf_counter()
        r = self.meme_out("sync", "--library", str(lib), "--peer", url, "--token", token)
        return r.stdout.strip(), time.perf_counter() - t0

    def dump(self, lib: Path) -> str:
        return self.meme_out("dump", "--library", str(lib)).stdout

    def leftovers(self) -> str:
        r = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {self.meme.name}"], capture_output=True, text=True)
        return r.stdout.strip()


def header(dump: str) -> dict:
    return json.loads(dump.splitlines()[0])


def h(s: str) -> str:
    return hashlib.sha256(s.encode()).hexdigest()


def demo(name: str, count: int, seed: int) -> Path:
    d = OUT / name
    if not (d / "manifest.json").is_file():
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", str(count), "--out", str(d),
                        "--seed", str(seed)], check=True)
    return d


def fresh(name: str) -> Path:
    p = LIVE / name
    if p.exists():
        shutil.rmtree(p)
    return p


def two_process(r: Run, lines: list[str]) -> None:
    imgs_a, imgs_b = demo("m5-demo-a", 40, 11), demo("m5-demo-b", 30, 12)
    shared = sorted(imgs_a.glob("*.png"))[0]
    shutil.copy(shared, imgs_b / "zz-shared.png")
    a, b = fresh("a"), fresh("b")
    lines.append(r.seed(a, imgs_a, 1500, 1))
    lines.append(r.seed(b, imgs_b, 800, 2))
    url_a, url_b = r.serve("serve-a", a, 45791), r.serve("serve-b", b, 45792)
    tok_b_at_a = r.pair(b, a, url_a)
    tok_a_at_b = r.pair(a, b, url_b)
    req = urllib.request.Request(f"{url_a}/changes?since={2**64 - 1}", headers={"Authorization": f"Bearer {tok_b_at_a}"})
    try:
        code = urllib.request.urlopen(req, timeout=5).status
    except urllib.error.HTTPError as e:
        code = e.code
    lines.append(f"GET /changes?since=2^64-1 with a valid token -> {code}（400 才是這版的 meme）")
    if code != 400:
        raise SystemExit("跑到的不是這個分支最新的 meme.exe")
    out1, t1 = r.sync(b, url_a, tok_b_at_a)
    out2, t2 = r.sync(a, url_b, tok_a_at_b)
    da, db = r.dump(a), r.dump(b)
    lines += [f"> meme sync --library b --peer {url_a}  ({t1:.3f}s)", out1,
              f"> meme sync --library a --peer {url_b}  ({t2:.3f}s)", out2,
              f"dump a header {header(da)}", f"dump b header {header(db)}",
              f"dump a sha256 {h(da)}", f"dump b sha256 {h(db)}",
              f"same sha256 different id kept as two memes: {sum(1 for l in da.splitlines()[1:] if json.loads(l)['facts']['sha256'] == sha_file(shared))}",
              f"all blobs present: a={all(json.loads(l)['blob'] for l in da.splitlines()[1:])} "
              f"b={all(json.loads(l)['blob'] for l in db.splitlines()[1:])}",
              f"PASS={da == db}"]
    (LIVE / "dump-a.txt").write_text(da, encoding="utf-8")
    (LIVE / "dump-b.txt").write_text(db, encoding="utf-8")


def unpaired(r: Run, lines: list[str]) -> None:
    url = f"http://{HOST}:45791"
    for path, token in [("/changes?since=0", None), ("/blob/" + "0" * 64, "f" * 64)]:
        req = urllib.request.Request(url + path)
        if token:
            req.add_header("Authorization", f"Bearer {token}")
        try:
            urllib.request.urlopen(req, timeout=5)
            lines.append(f"GET {path} -> 200 (FAIL)")
        except urllib.error.HTTPError as e:
            lines.append(f"GET {path} token={'bogus' if token else 'none'} -> {e.code} {e.read().decode('utf-8')}")
    time.sleep(0.2)
    log = (LIVE / "serve-a.log").read_text(encoding="utf-8")
    hits = [l for l in log.splitlines() if l.startswith("unpaired device from")]
    lines += ["serve-a.log:", *hits, f"PASS={len(hits) >= 2 and all(l == 'unpaired device from 127.0.0.1' for l in hits)}"]


def bind(r: Run, lines: list[str]) -> None:
    """netstat 在 Claude Code 的殼裡看不到這些 listener（實測：只列出 PID 0 的幾列），所以照實記下，
    再記下 serve 自己印的綁定位址，並試連：從 127.0.0.1 要通、從本機的區網位址要連不上（往外連不會觸發防火牆詢問）。
    連不上可能是逾時（防火牆丟包）而不是被拒絕，所以這只是旁證；正證是 serve 只對它印出來的位址各開一個 listener。"""
    ns = subprocess.run("netstat -ano | findstr 4579", shell=True, capture_output=True, text=True).stdout
    listen = [l for l in ns.splitlines() if "LISTENING" in l]
    lines += ["> netstat -ano | findstr 4579（LISTENING 列）", *(listen or ["（沒有列出）"])]
    said = [l for name in ("serve-a", "serve-b")
            for l in (LIVE / f"{name}.log").read_text(encoding="utf-8").splitlines() if l.startswith("listening on")]
    lines += ["serve 自己印的綁定位址：", *said]
    lan = sorted({ip for ip in socket.gethostbyname_ex(socket.gethostname())[2] if not ip.startswith("127.")})
    ok = all(l.startswith("listening on http://127.0.0.1:") for l in said) and len(said) == 2
    for ip in ["127.0.0.1", *lan]:
        for port in (45791, 45792):
            try:
                socket.create_connection((ip, port), timeout=1).close()
                result = "connected"
            except OSError as e:
                result = f"not reachable ({e.__class__.__name__})"
            lines.append(f"connect {ip}:{port} -> {result}")
            ok &= (result == "connected") == (ip == "127.0.0.1")
    lines.append(f"本機區網位址：{lan}")
    lines.append(f"PASS={ok and bool(lan)}")


def perf_and_kill(r: Run, perf: list[str], kill: list[str]) -> None:
    images = demo("m5-demo", 200, 5)
    p = fresh("p")
    perf.append(r.seed(p, images, 10_000, 3))
    url = r.serve("serve-p", p, 45793)
    total = header(r.dump(p))["changes"]
    times = []
    for i in range(3):
        q = fresh(f"q{i}")
        r.meme_out("init", "--library", str(q))
        tok = r.pair(q, p, url)
        out, t = r.sync(q, url, tok)
        same = r.dump(q) == r.dump(p)
        times.append(t)
        perf.append(f"run {i + 1}: {t:.3f}s wall  | {out} | dump equal={same}")
    perf.append(f"changes={total} median={statistics.median(times):.3f}s budget=10s PASS={max(times) < 10}")

    for victim in ["client", "server"]:
        k = fresh(f"k-{victim}")
        r.meme_out("init", "--library", str(k))
        tok = r.pair(k, p, url)
        delay = statistics.median(times) * 0.3
        proc = subprocess.Popen([str(r.meme), "sync", "--library", str(k), "--peer", url, "--token", tok],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        time.sleep(delay)
        if victim == "client":
            proc.kill()
        else:
            r.stop("serve-p")
        _, err = proc.communicate()
        partial = header(r.dump(k))["changes"]
        kill.append(f"[{victim}] killed after {delay:.3f}s; sync exit={proc.returncode}; stderr={err.strip()!r}; "
                    f"changes on k after kill={partial}/{total}")
        if victim == "server":
            url = r.serve("serve-p", p, 45793)
        out, t = r.sync(k, url, tok)
        dk, dp = r.dump(k), r.dump(p)
        kill += [f"[{victim}] rerun ({t:.3f}s): {out}", f"dump k sha256 {h(dk)}", f"dump p sha256 {h(dp)}",
                 f"[{victim}] mid-way={0 < partial < total} PASS={dk == dp}"]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", required=True, type=Path)
    a = ap.parse_args()
    rel = a.target / "release"
    bins = OUT / "m5-bin"
    bins.mkdir(parents=True, exist_ok=True)
    meme = bins / "meme-m5.exe"
    seeder = bins / "seed_library-m5.exe"
    # 別人的 release\meme.exe 在跑時 cargo 搬不上去（os error 5），但 deps\meme.exe 已經是剛連結好的那支。
    built = max([rel / "meme.exe", rel / "deps" / "meme.exe"], key=lambda f: f.stat().st_mtime)
    shutil.copyfile(built, meme)
    shutil.copyfile(rel / "examples" / "seed_library.exe", seeder)
    r = Run(meme, seeder)
    help_text = r.meme_out("--help").stdout
    if not all(w in help_text for w in ["serve", "pair-pin", "sync", "dump"]):
        raise SystemExit(f"{meme} 不是這個分支的 meme（沒有 serve／dump）")
    LIVE.mkdir(parents=True, exist_ok=True)
    files = {k: [f"exe {meme}（複製自 {built}）", f"time {time.strftime('%Y-%m-%d %H:%M:%S')}"] for k in
             ["two-process", "unpaired", "bind", "perf", "kill-resume"]}
    try:
        two_process(r, files["two-process"])
        unpaired(r, files["unpaired"])
        bind(r, files["bind"])
        perf_and_kill(r, files["perf"], files["kill-resume"])
    finally:
        r.stop_all()
        time.sleep(0.5)
        left = r.leftovers()
        for k in files:
            files[k].append(f"leftover processes after stop: {left}")
        for k, v in files.items():
            (OUT / f"m5-{k}.txt").write_text("\n".join(v) + "\n", encoding="utf-8")
    for k, v in files.items():
        print(f"== m5-{k}.txt")
        print("\n".join(v))


if __name__ == "__main__":
    main()
