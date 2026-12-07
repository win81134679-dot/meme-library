r"""Android 直連同步對真的 `meme serve` 的實機驗證：跑 Kotlin 的 InteropTest，比對手機與電腦的 `meme dump`；
另外在真的 `meme serve` 上把 `meme pair-qr` 發的 QR 碼兌換一次。

    cargo build --release -p meme-cli --bin meme          （worktree 裡編時 CARGO_TARGET_DIR 指回主專案的 desktop\target）
    <office venv>\python.exe tools\android_interop.py [--exe <meme.exe>] [--qr-only]

做的事：
1. 把 meme.exe 複製到 out\android-interop\bin\meme-interop.exe（各 worktree 共用 target，原檔隨時會被別的分支重編蓋掉或鎖住；
   out\ 在專案裡，不是 AppData／Temp）。
2. QR 兌換：建一個新庫、開 `meme serve --bind 127.0.0.1`、`meme pair-qr` 發碼，照協定 `POST /pair` 帶 QR 裡的 `pair_token`，
   拿到權杖後 `/status` 要是已配對、名稱跟 QR 碼裡的一樣；同一張碼再兌換要 403 `pair_token_invalid`；`meme devices` 列得到它；
   `meme unpair` 之後同一個權杖拉 `/changes` 要 401。
3. （沒給 --qr-only 時）用 make_demo_library.py 產兩組假圖（電腦 12 張、手機 3 張），寫 %USERPROFILE%\.meme-build\interop.json
   （ASCII 路徑：Gradle 的測試 JVM 用 ANSI 字碼頁讀自己的參數，中文路徑會壞），
   跑 `gradlew testDebugUnitTest --tests app.memelib.sync.InteropTest --rerun -Pmeme.interop=<那個檔>`。
   InteropTest 自己開 `meme serve --bind 127.0.0.1`、`meme pair-pin`、配對、四輪同步、`meme dump` 逐張比對，最後關掉伺服器；
   另一個測試讓 AutoSync 自己跑：手機改的幾秒內到電腦、電腦 `meme tag` 的幾秒內到手機（兩個測試都要跑到）。
4. 確認測試真的跑了（不是被跳過）、沒有殘留的 meme-interop.exe，結果寫到 out\android-interop\run.txt。
"""
from __future__ import annotations

import argparse
import base64
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "out" / "android-interop"
BUILD = Path.home() / ".meme-build"
EXE_NAME = "meme-interop.exe"
JBR = Path(r"C:\Program Files\Android\Android Studio\jbr")
NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def child_env() -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if k != "SSLKEYLOGFILE"}
    if "JAVA_HOME" not in env and JBR.is_dir():
        env["JAVA_HOME"] = str(JBR)
    return env


def demo(name: str, count: int, seed: int) -> Path:
    d = WORK / name
    if d.exists():
        shutil.rmtree(d)
    subprocess.run([sys.executable, str(ROOT / "tools" / "make_demo_library.py"), "--count", str(count), "--out", str(d),
                    "--seed", str(seed)], check=True, env=child_env())
    return d


def leftovers() -> str:
    r = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {EXE_NAME}"], capture_output=True, text=True, errors="replace")
    return r.stdout.strip()


def junit(xml: Path) -> dict[str, int]:
    text = xml.read_text(encoding="utf-8")
    m = re.search(r'tests="(\d+)" skipped="(\d+)" failures="(\d+)" errors="(\d+)"', text)
    if not m:
        raise SystemExit(f"讀不懂 {xml}")
    return dict(zip(["tests", "skipped", "failures", "errors"], map(int, m.groups())))


def meme(exe: Path, *args: str) -> str:
    r = subprocess.run([str(exe), *args], capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode != 0:
        raise RuntimeError(f"meme {' '.join(args)} 失敗（{r.returncode}）：{r.stderr.strip()}")
    return r.stdout


def http(method: str, url: str, body: dict | None = None, token: str | None = None) -> tuple[int, dict]:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    if data is not None:
        req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    try:
        with NO_PROXY.open(req, timeout=10) as resp:
            return resp.status, json.loads(resp.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def decode_qr(code: str) -> dict:
    prefix, version, body = code.split(":", 2)
    assert (prefix, version) == ("memelib", "1"), code
    return json.loads(base64.urlsafe_b64decode(body + "=" * (-len(body) % 4)))


def qr_check(exe: Path) -> tuple[bool, list[str]]:
    lib = WORK / "qr-lib"
    if lib.exists():
        shutil.rmtree(lib)
    meme(exe, "init", "--library", str(lib))
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    addr = f"127.0.0.1:{port}"
    base = f"http://{addr}"
    log_path = WORK / "qr-serve.log"
    lines: list[str] = []
    checks: list[tuple[str, bool]] = []
    with log_path.open("wb") as log:
        server = subprocess.Popen([str(exe), "serve", "--library", str(lib), "--bind", "127.0.0.1", "--port", str(port)],
                                  stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in range(200):
                try:
                    if http("GET", f"{base}/status")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(0.05)
            else:
                raise RuntimeError("meme serve 沒有起來")
            printed = meme(exe, "pair-qr", "--library", str(lib), "--addr", addr).splitlines()
            payload = decode_qr(printed[0])
            lines.append(f"pair-qr：{printed[0][:24]}…（{len(printed[0])} 字）；{printed[1]}")
            lines.append(f"QR 內容：pc_name={payload['pc_name']!r}、addrs={payload['addrs']}、expires_at={payload['expires_at']}")
            checks.append(("QR 的位址是 serve 綁的那個", payload["addrs"] == [addr]))

            request = {"pair_token": payload["pair_token"], "device": "interop-qr", "name": "InteropQR"}
            code, resp = http("POST", f"{base}/pair", request)
            lines.append(f"POST /pair（QR）：{code}，device={resp.get('device')}、name={resp.get('name')!r}")
            checks.append(("QR 兌換成功（200、64 hex 權杖）", code == 200 and re.fullmatch(r"[0-9a-f]{64}", resp.get("token", "")) is not None))
            token = resp.get("token", "")
            code, st = http("GET", f"{base}/status", token=token)
            lines.append(f"GET /status（帶權杖）：{code}，paired={st.get('paired')}、name={st.get('name')!r}")
            checks.append(("權杖有效、/status 的名稱跟 QR 一樣", st.get("paired") is True and st.get("name") == payload["pc_name"]
                           and resp.get("name") == payload["pc_name"]))
            code, again = http("POST", f"{base}/pair", dict(request, device="interop-qr-2"))
            lines.append(f"同一張 QR 再兌換：{code} {again.get('error')}")
            checks.append(("同一張 QR 不能配第二台", (code, again.get("error")) == (403, "pair_token_invalid")))

            code, _ = http("GET", f"{base}/changes?since=0", token=token)
            listed = meme(exe, "devices", "--library", str(lib)).strip()
            lines.append(f"meme devices：{listed}")
            checks.append(("devices 列得到它、拉到底後有最後同步", listed.startswith("interop-qr\tInteropQR\t") and "最後同步 剛剛" in listed))
            lines.append("meme unpair：" + meme(exe, "unpair", "interop-qr", "--library", str(lib)).strip())
            code, err = http("GET", f"{base}/changes?since=0", token=token)
            lines.append(f"撤銷後 GET /changes：{code} {err.get('error') if err else ''}")
            checks.append(("撤銷後同一個權杖 401", code == 401))
        finally:
            server.terminate()
            server.wait(10)
    log_text = log_path.read_text(encoding="utf-8", errors="replace").strip()
    lines.append("serve 的紀錄：")
    lines += ["  " + line for line in log_text.splitlines()]
    lines += [f"[{'PASS' if ok else 'FAIL'}] {name}" for name, ok in checks]
    return all(ok for _, ok in checks), lines


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", type=Path, default=ROOT / "desktop" / "target" / "release" / "meme.exe")
    ap.add_argument("--qr-only", action="store_true", help="只跑 QR 兌換那一段，不跑 gradle")
    args = ap.parse_args()
    if not args.exe.is_file():
        raise SystemExit(f"找不到 {args.exe}；先 cargo build --release -p meme-cli --bin meme")

    WORK.mkdir(parents=True, exist_ok=True)
    bin_dir = WORK / "bin"
    bin_dir.mkdir(exist_ok=True)
    exe = bin_dir / EXE_NAME
    shutil.copy2(args.exe, exe)
    version = subprocess.run([str(exe), "--version"], capture_output=True, text=True, encoding="utf-8", check=True).stdout.strip()

    qr_ok, qr_lines = qr_check(exe)
    lines = [f"meme：{version}（{args.exe}）", "", "== QR 兌換（真的 meme serve）", *qr_lines]

    gradle_ok = True
    if not args.qr_only:
        pc_images = demo("demo-pc", 12, 21)
        phone_images = demo("demo-phone", 3, 22)
        BUILD.mkdir(exist_ok=True)
        cfg = BUILD / "interop.json"
        cfg.write_text(json.dumps({"exe": str(exe), "work": str(WORK), "pc_images": str(pc_images),
                                   "phone_images": str(phone_images)}, ensure_ascii=False), encoding="utf-8")
        report = WORK / "interop-report.txt"
        if report.exists():
            report.unlink()
        gradle = subprocess.run(
            [str(ROOT / "android" / "gradlew.bat"), "testDebugUnitTest", "--tests", "app.memelib.sync.InteropTest", "--rerun",
             f"-Pmeme.interop={cfg}", "--console=plain", "-q"],
            cwd=ROOT / "android", env=child_env(), capture_output=True, text=True, errors="replace",
        )
        result = junit(BUILD / "app" / "test-results" / "testDebugUnitTest" / "TEST-app.memelib.sync.InteropTest.xml")
        lines += ["", "== Kotlin InteropTest", f"gradle 結束碼：{gradle.returncode}", f"InteropTest：{result}"]
        if report.exists():
            lines += ["", report.read_text(encoding="utf-8").rstrip()]
        if gradle.returncode != 0:
            lines += ["", "gradle 輸出：", (gradle.stdout + gradle.stderr)[-4000:]]
        ran = result["tests"] == 2 and result["skipped"] == 0 and result["failures"] == 0 and result["errors"] == 0
        gradle_ok = gradle.returncode == 0 and ran

    left = leftovers()
    lines += ["", "殘留行程檢查（tasklist）：", left]
    text = "\n".join(lines) + "\n"
    (WORK / "run.txt").write_text(text, encoding="utf-8")
    sys.stdout.buffer.write(text.encode("utf-8"))
    return 0 if qr_ok and gradle_ok and EXE_NAME not in left else 1


if __name__ == "__main__":
    sys.exit(main())
