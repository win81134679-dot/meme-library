# 梗圖庫

把散在各處的梗圖收進一個庫，聊天時按快捷鍵、打兩個字、Enter，就能把圖貼出去。
圖裡的字會被自動辨識（OCR），不必先打標籤也找得到。要改圖時，在 IG 式編輯器裡加字、裁切、拼圖、去掉原本的字，改完另存成新的一張，原圖不動。

- **Windows 桌面版**：Rust＋egui。
- **Android 版**：Kotlin＋Jetpack Compose。
- **同步**：雙向、自動，不用按按鈕。手機上收圖、加標籤、刪除，約 2 秒後到電腦；電腦上的新圖，手機 App 開著時約 15 秒內出現，一打開 App 也會馬上同步一次。電腦保存全部原圖。手機在同一個區網或 VPN 時直接跟電腦同步；連不到電腦時，可以改走你自己的 S3 相容儲存桶（Cloudflare R2、Backblaze B2、MinIO…，預設關）。

## 能做什麼

| | 電腦 | 手機 |
|---|---|---|
| 收圖 | 拖進視窗、Ctrl+V、檔案總管右鍵「加入梗圖庫」 | 從任何 App 分享進來 |
| 找圖 | 圖裡的字、標籤、備註全文搜尋 | 同左（手機自己辨識，電腦同步後改用電腦的結果） |
| 貼圖 | 任何程式按 **Ctrl+Alt+M** 叫出快速面板，Enter 複製（LINE、Discord 都貼得進去，GIF 會動） | 分享到 LINE、IG、Threads… |
| 改圖 | 加字、裁切旋轉、拼圖、GIF 加字與調速、去掉原本的字 | 加字、裁切旋轉、拼圖、去字 |
| 配對 | 設定頁顯示 QR 碼與 6 碼 | 掃 QR 或輸入 6 碼；可以配好幾台電腦 |

刪除一律先進回收區；相同的圖只收一次，很像的圖會先問你。

## 安裝

到 [Releases](https://github.com/win81134679-dot/meme-library/releases) 下載：

- **電腦**：`meme-library-setup-<版本>.exe`。不需要系統管理員；第一次開同步時 Windows 防火牆會問一次，按「允許」。手機走 OpenVPN 時，VPN 網卡通常被當成「公用網路」，那一格也要勾；手機連不到時照 [`docs/安裝程式.md`〈手機連不到電腦時〉](docs/安裝程式.md#手機連不到電腦時) 查。
- **手機**：`meme-library-<版本>.apk`（64 位元 Android 10 以上）。第一次要允許「安裝不明應用程式」。

程式沒有程式碼簽章，Windows SmartScreen 與防毒可能會提醒，請自行判斷。

## 更新

裝好的梗圖庫每天最多自己查一次有沒有新版（GitHub Releases），有新版只發通知，不會自己裝：

- **電腦**：打開「設定 › 關於」按「下載並安裝」，下載完再按「安裝」。梗圖庫會自己關掉並打開安裝程式，圖與設定都留著。系統匣圖示按右鍵的「檢查更新」可以隨時查。
- **手機**：點通知或打開「設定 › 關於」，按「下載並安裝」再按「安裝」。

下載的檔案都會先核對簽章與內容，對不上就刪掉並告訴你。細節在 [`docs/更新機制.md`](docs/更新機制.md)。

## 從原始碼建置

```powershell
# 桌面（需要 Rust stable、Windows 10 以上）
cd desktop
cargo fmt --check; cargo clippy --workspace -- -D warnings; cargo test --workspace
cargo build --release          # target\release\meme-gui.exe（主程式）、meme.exe（命令列）

# Android（需要 JDK 17 以上、Android SDK）
cd android
.\gradlew.bat testDebugUnitTest assembleDebug
```

安裝檔用 [Inno Setup 6](https://jrsoftware.org/isinfo.php) 編：`powershell -File tools\build-installer.ps1 [-Apk]`，產物在 `out\installer\`；`dist\v<版本>\` 只放發佈到 GitHub 的正式版。
沒有發佈用的金鑰（`signing\`，不在 repo 裡）時，Android release 會用 debug 金鑰簽並印警告。

## 文件

| 想知道 | 看 |
|---|---|
| 資料長什麼樣（Change、Op、編輯文件） | [`docs/資料形狀.md`](docs/資料形狀.md) |
| 電腦與手機怎麼同步、怎麼配對 | [`docs/協定.md`](docs/協定.md)，測試向量在 `docs/vectors/` |
| 雲端儲存桶怎麼用 | [`docs/雲端信箱.md`](docs/雲端信箱.md) |
| 安裝程式做了什麼、不做什麼 | [`docs/安裝程式.md`](docs/安裝程式.md) |
| 更新機制與發版 | [`docs/更新機制.md`](docs/更新機制.md) |
| 介面設計系統 | [`DESIGN.md`](DESIGN.md)，草圖在 `mockup/`（`mockup/畫面/*.png`） |
| 字型授權 | [`docs/legal/字型授權.md`](docs/legal/字型授權.md)（編輯器的字型全部是 SIL OFL） |

## 改草圖

改 `mockup/src/` 底下的檔，再用裝了 Playwright 的 Python 重建：`python mockup/build.py`（或 `python mockup/build.py editor` 只重建一頁）。
`mockup/*.html` 與 `mockup/畫面/*.png` 都是產物，不要直接改。
