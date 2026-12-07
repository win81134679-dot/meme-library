//! 自動更新的視窗程式這一半（判斷與傳輸在 `meme_core::update`，流程在 `docs\更新機制.md`）：
//! 一天最多自動查一次、有新版只通知，使用者按「下載並安裝」才下載到「下載\梗圖庫更新」，
//! 核對過、再按「安裝」才開安裝檔，接著程式自己結束（安裝程式的 AppMutex 才不會擋）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui;
use meme_core::update::{self, Offer, Platform, Source, TrustedKey, UpdateError, Verdict, Version};

use crate::services::Task;

/// 測試與截圖把下載資料夾換掉（不寫進使用者的「下載」）。
pub const DIR_ENV: &str = "MEME_UPDATE_DIR";
const DIR_NAME: &str = "梗圖庫更新";

/// 打開下載好的安裝檔。正式版用 `ShellExecuteW`；截圖、測試換成只記下來的版本，絕不真的執行。
pub trait Launcher: Send {
    fn launch(&self, installer: &Path) -> std::io::Result<()>;
}

pub struct ShellLauncher;

impl Launcher for ShellLauncher {
    #[cfg(windows)]
    fn launch(&self, installer: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt as _;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
        let verb = wide("open".as_ref());
        let file = wide(installer.as_os_str());
        // SAFETY: 兩個字串都以 0 結尾、活到呼叫結束；其餘參數照文件給 null。
        let code = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        // 文件：回傳值大於 32 才是成功
        if code > 32 {
            Ok(())
        } else {
            Err(std::io::Error::other(format!("ShellExecute 回傳 {code}")))
        }
    }

    #[cfg(not(windows))]
    fn launch(&self, _installer: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("只有 Windows 版會開安裝檔"))
    }
}

/// 截圖與 `--do update-install`：印一行讓腳本核對，不執行任何東西。
pub struct PrintLauncher;

impl Launcher for PrintLauncher {
    fn launch(&self, installer: &Path) -> std::io::Result<()> {
        println!("update_launch path={}", installer.display());
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub enum Phase {
    /// 這次開程式還沒查過。
    Idle,
    /// `before` 是查之前的狀態：自動檢查連不上時回到它。
    Checking {
        before: Box<Phase>,
    },
    Latest,
    Available(Offer),
    /// 有新版，但這版低於清單的 `min_version`，只能到下載頁重裝。
    ManualOnly(Version),
    Downloading {
        offer: Offer,
        received: Arc<AtomicU64>,
    },
    Ready {
        offer: Offer,
        path: PathBuf,
    },
    Failed {
        message: String,
        /// 下載或安裝失敗時保留，按鈕變「重新下載」；查詢失敗是 `None`。
        offer: Option<Offer>,
    },
}

/// `poll` 告訴畫面該發系統通知的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// 自動檢查找到新版（手動檢查時使用者正看著設定頁，不另外通知）。
    Found(Version),
}

enum Outcome {
    Checked {
        manual: bool,
        result: Result<Verdict, UpdateError>,
    },
    Downloaded {
        offer: Offer,
        result: Result<PathBuf, UpdateError>,
    },
}

pub struct Updater {
    pub phase: Phase,
    task: Option<Task<Outcome>>,
    source: Source,
    key: TrustedKey,
    pub current: Version,
    pub dir: PathBuf,
    launcher: Box<dyn Launcher>,
}

impl Updater {
    pub fn new(launcher: Box<dyn Launcher>) -> Updater {
        Updater::with(
            Source::release(),
            TrustedKey::release(),
            download_dir(),
            launcher,
        )
    }

    pub fn with(
        source: Source,
        key: TrustedKey,
        dir: PathBuf,
        launcher: Box<dyn Launcher>,
    ) -> Updater {
        Updater {
            phase: Phase::Idle,
            task: None,
            source,
            key,
            current: Version::current(),
            dir,
            launcher,
        }
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.busy() {
            return;
        }
        let before = Box::new(std::mem::replace(&mut self.phase, Phase::Idle));
        self.phase = Phase::Checking { before };
        let (source, key, current) = (self.source.clone(), self.key.clone(), self.current);
        self.task = Some(Task::spawn(ctx, move || Outcome::Checked {
            manual,
            result: update::fetch(&source, &key)
                .map(|m| update::judge(&m, current, Platform::Windows)),
        }));
    }

    /// 「下載並安裝」與「重新下載」。
    pub fn download(&mut self, ctx: &egui::Context) {
        let offer = match &self.phase {
            Phase::Available(o) => o.clone(),
            Phase::Failed { offer: Some(o), .. } => o.clone(),
            _ => return,
        };
        if self.busy() {
            return;
        }
        let received = Arc::new(AtomicU64::new(0));
        self.phase = Phase::Downloading {
            offer: offer.clone(),
            received: received.clone(),
        };
        let dir = self.dir.clone();
        let repaint = ctx.clone();
        self.task = Some(Task::spawn(ctx, move || {
            let result = update::download(&offer.asset, &dir, &|n| {
                received.store(n, Ordering::Relaxed);
                repaint.request_repaint();
            });
            Outcome::Downloaded { offer, result }
        }));
    }

    /// 收背景工作的結果。自動檢查連不上就安靜回到原本的狀態，不打擾使用者。
    pub fn poll(&mut self) -> Option<Notice> {
        let outcome = self.task.as_ref()?.poll()?;
        self.task = None;
        match outcome {
            Outcome::Checked { manual, result } => {
                let before = match std::mem::replace(&mut self.phase, Phase::Idle) {
                    Phase::Checking { before, .. } => *before,
                    other => other,
                };
                match result {
                    Ok(Verdict::UpToDate) => self.phase = Phase::Latest,
                    Ok(Verdict::Available(offer)) => {
                        let v = offer.version;
                        self.phase = Phase::Available(offer);
                        return (!manual).then_some(Notice::Found(v));
                    }
                    Ok(Verdict::ManualOnly { version }) => {
                        self.phase = Phase::ManualOnly(version);
                        return (!manual).then_some(Notice::Found(version));
                    }
                    Err(e) if manual => {
                        self.phase = Phase::Failed {
                            message: e.to_string(),
                            offer: None,
                        }
                    }
                    Err(_) => self.phase = before,
                }
            }
            Outcome::Downloaded { offer, result } => {
                self.phase = match result {
                    Ok(path) => Phase::Ready { offer, path },
                    Err(e) => Phase::Failed {
                        message: e.to_string(),
                        offer: Some(offer),
                    },
                };
            }
        }
        None
    }

    /// 「安裝」：開之前再核對一次檔案（下載完到按下去之間可能被換掉），然後交給 launcher。
    /// 回 `true` 代表安裝程式已經開了，呼叫端要結束程式。
    pub fn install(&mut self) -> bool {
        let Phase::Ready { offer, path } = &self.phase else {
            return false;
        };
        let (offer, path) = (offer.clone(), path.clone());
        if let Err(e) = update::check_file(&path, &offer.asset) {
            let _ = std::fs::remove_file(&path);
            self.phase = Phase::Failed {
                message: format!("{e}；安裝檔已刪除，請重新下載"),
                offer: Some(offer),
            };
            return false;
        }
        match self.launcher.launch(&path) {
            Ok(()) => true,
            Err(e) => {
                self.phase = Phase::Failed {
                    message: format!("開不了安裝程式：{e}"),
                    offer: Some(offer),
                };
                false
            }
        }
    }
}

impl crate::app::App {
    /// 每一格：收背景結果；自動檢查一個日曆日最多一次（截圖、量測、第二個行程不查）。
    pub fn update_tick(&mut self) {
        if let Some(Notice::Found(version)) = self.updater.poll() {
            self.system_notify(
                "梗圖庫有新版",
                &format!("{version} 可以更新了；到「設定 › 關於」下載並安裝"),
            );
            self.update_menu();
        }
        if self.headless || self.other_instance || self.updater.busy() {
            return;
        }
        let now = meme_core::model::Time::now();
        if update::due(self.config.last_update_check, now) {
            // 先記下再查：連不上也算查過，隔天再試，不在同一天反覆打 GitHub
            self.config.last_update_check = Some(now);
            self.save_config();
            self.updater.check(&self.ctx, false);
        }
        // 常駐在系統匣時畫面可能很久不重畫；至少每小時醒一次，跨日後才查得到
        self.ctx
            .request_repaint_after(std::time::Duration::from_secs(3600));
    }

    /// 設定頁與系統匣的「檢查更新」。
    pub fn check_update_now(&mut self) {
        self.updater.check(&self.ctx, true);
    }

    pub fn download_update(&mut self) {
        self.updater.download(&self.ctx);
    }

    /// 「安裝」：安裝程式開了就結束自己，讓安裝程式蓋過 exe。
    pub fn install_update(&mut self) {
        if self.updater.install() {
            self.quit();
        }
    }

    /// 系統匣「檢查更新」右邊的字。
    pub fn update_menu_label(&self) -> Option<String> {
        match &self.updater.phase {
            Phase::Available(o) | Phase::Ready { offer: o, .. } => {
                Some(format!("有新版 {}", o.version))
            }
            Phase::ManualOnly(v) => Some(format!("有新版 {v}")),
            _ => None,
        }
    }
}

/// `下載\梗圖庫更新`：使用者看得到、需要時自己找得到的地方（不放 Temp、AppData）。
fn download_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(DIR_ENV).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_default()
        .join(DIR_NAME)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use base64::Engine as _;

    /// 記下每次被叫去開的檔，什麼都不執行。
    #[derive(Clone, Default)]
    pub(crate) struct Recorder(pub Arc<Mutex<Vec<PathBuf>>>);

    impl Launcher for Recorder {
        fn launch(&self, installer: &Path) -> std::io::Result<()> {
            self.0.lock().unwrap().push(installer.to_path_buf());
            Ok(())
        }
    }

    struct Vectors {
        key: TrustedKey,
        manifest: Vec<u8>,
        signature: Vec<u8>,
    }

    fn vectors() -> Vectors {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/update-vectors.json");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        Vectors {
            key: TrustedKey::from_spki_base64(v["public_key"].as_str().unwrap()).unwrap(),
            manifest: base64::engine::general_purpose::STANDARD
                .decode(v["manifest"].as_str().unwrap())
                .unwrap(),
            signature: v["signature_low_s"].as_str().unwrap().as_bytes().to_vec(),
        }
    }

    /// 本機假伺服器：路徑 → 內容，其餘 404。回 `http://127.0.0.1:<port>`。
    fn serve(routes: HashMap<String, Vec<u8>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut req = Vec::new();
                let mut b = [0u8; 1];
                while !req.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) == 1 {
                    req.push(b[0]);
                }
                let line = String::from_utf8_lossy(&req);
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = match routes.get(&path) {
                    Some(body) => ("200 OK", body.as_slice()),
                    None => ("404 Not Found", &[][..]),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s
                    .write_all(head.as_bytes())
                    .and_then(|()| s.write_all(body));
            }
        });
        base
    }

    fn settle(u: &mut Updater) -> Option<Notice> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while u.busy() {
            assert!(Instant::now() < deadline, "背景工作 10 秒內要回來");
            if let Some(n) = u.poll() {
                return Some(n);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    fn updater(base: &str, dir: &Path, current: &str, rec: &Recorder) -> Updater {
        let t = vectors();
        let mut u = Updater::with(
            Source {
                manifest_url: format!("{base}/update.json"),
            },
            t.key,
            dir.to_path_buf(),
            Box::new(rec.clone()),
        );
        u.current = current.parse().unwrap();
        u
    }

    /// 清單上的檔案換成假伺服器上的位址：清單本身照樣要用測試金鑰簽過的那份，
    /// 所以這裡改的是已解析的 `Offer`，模擬「驗簽過之後」的下載步驟。
    fn point_offer_at(u: &mut Updater, base: &str, body: &[u8]) {
        use sha2::Digest as _;
        let Phase::Available(offer) = &mut u.phase else {
            panic!("要先有新版：{:?}", u.phase)
        };
        let hex: String = sha2::Sha256::digest(body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        offer.asset = serde_json::from_value(serde_json::json!({
            "name": offer.asset.name.as_str(), "url": format!("{base}/setup.exe"),
            "size": body.len(), "sha256": hex,
        }))
        .unwrap();
    }

    #[test]
    fn a_newer_signed_manifest_offers_it_and_only_automatic_checks_notify() {
        let t = vectors();
        let base = serve(HashMap::from([
            ("/update.json".to_string(), t.manifest.clone()),
            ("/update.json.sig".to_string(), t.signature.clone()),
        ]));
        let tmp = tempfile::tempdir().unwrap();
        let rec = Recorder::default();
        let ctx = egui::Context::default();

        let mut auto = updater(&base, tmp.path(), "0.1.0", &rec);
        auto.check(&ctx, false);
        assert_eq!(
            settle(&mut auto),
            Some(Notice::Found("0.2.0".parse().unwrap()))
        );
        assert!(matches!(&auto.phase, Phase::Available(o) if o.version.to_string() == "0.2.0"));

        let mut manual = updater(&base, tmp.path(), "0.1.0", &rec);
        manual.check(&ctx, true);
        assert_eq!(settle(&mut manual), None, "手動檢查不發系統通知");
        assert!(matches!(manual.phase, Phase::Available(_)));

        let mut same = updater(&base, tmp.path(), "0.2.0", &rec);
        same.check(&ctx, false);
        assert_eq!(settle(&mut same), None);
        assert!(matches!(same.phase, Phase::Latest));
    }

    #[test]
    fn network_failure_is_silent_for_automatic_checks_and_shown_for_manual_ones() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        drop(l);
        let tmp = tempfile::tempdir().unwrap();
        let rec = Recorder::default();
        let ctx = egui::Context::default();

        let mut auto = updater(&base, tmp.path(), "0.1.0", &rec);
        auto.check(&ctx, false);
        assert_eq!(settle(&mut auto), None);
        assert!(
            matches!(auto.phase, Phase::Idle),
            "回到查之前的樣子：{:?}",
            auto.phase
        );

        let mut manual = updater(&base, tmp.path(), "0.1.0", &rec);
        manual.check(&ctx, true);
        settle(&mut manual);
        assert!(
            matches!(&manual.phase, Phase::Failed { message, offer: None } if message.contains("連不上")),
            "{:?}",
            manual.phase
        );
    }

    #[test]
    fn install_rechecks_the_file_then_hands_it_to_the_launcher() {
        let t = vectors();
        let body = b"pretend installer bytes".to_vec();
        let base = serve(HashMap::from([
            ("/update.json".to_string(), t.manifest.clone()),
            ("/update.json.sig".to_string(), t.signature.clone()),
            ("/setup.exe".to_string(), body.clone()),
        ]));
        let tmp = tempfile::tempdir().unwrap();
        let rec = Recorder::default();
        let ctx = egui::Context::default();
        let mut u = updater(&base, tmp.path(), "0.1.0", &rec);
        u.check(&ctx, true);
        settle(&mut u);
        point_offer_at(&mut u, &base, &body);
        u.download(&ctx);
        settle(&mut u);
        let Phase::Ready { path, .. } = u.phase.clone() else {
            panic!("要下載好：{:?}", u.phase)
        };
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert!(
            rec.0.lock().unwrap().is_empty(),
            "下載完還沒按安裝，不開任何東西"
        );
        assert!(u.install(), "安裝程式開了，呼叫端要結束");
        assert_eq!(*rec.0.lock().unwrap(), vec![path]);
    }

    #[test]
    fn a_file_swapped_after_download_is_deleted_instead_of_launched() {
        let t = vectors();
        let body = b"pretend installer bytes".to_vec();
        let base = serve(HashMap::from([
            ("/update.json".to_string(), t.manifest.clone()),
            ("/update.json.sig".to_string(), t.signature.clone()),
            ("/setup.exe".to_string(), body.clone()),
        ]));
        let tmp = tempfile::tempdir().unwrap();
        let rec = Recorder::default();
        let ctx = egui::Context::default();
        let mut u = updater(&base, tmp.path(), "0.1.0", &rec);
        u.check(&ctx, true);
        settle(&mut u);
        point_offer_at(&mut u, &base, &body);
        u.download(&ctx);
        settle(&mut u);
        let Phase::Ready { path, .. } = u.phase.clone() else {
            panic!("{:?}", u.phase)
        };
        std::fs::write(&path, b"pretend installer BYTES").unwrap();
        assert!(!u.install());
        assert!(rec.0.lock().unwrap().is_empty(), "沒有開被換掉的檔");
        assert!(!path.exists(), "被換掉的檔刪了");
        assert!(
            matches!(u.phase, Phase::Failed { offer: Some(_), .. }),
            "可以重新下載"
        );
    }

    #[test]
    fn a_download_that_does_not_match_the_manifest_is_reported_and_removed() {
        let t = vectors();
        let base = serve(HashMap::from([
            ("/update.json".to_string(), t.manifest.clone()),
            ("/update.json.sig".to_string(), t.signature.clone()),
            ("/setup.exe".to_string(), b"tampered on the wire".to_vec()),
        ]));
        let tmp = tempfile::tempdir().unwrap();
        let rec = Recorder::default();
        let ctx = egui::Context::default();
        let mut u = updater(&base, tmp.path(), "0.1.0", &rec);
        u.check(&ctx, true);
        settle(&mut u);
        point_offer_at(&mut u, &base, b"the genuine installer");
        u.download(&ctx);
        settle(&mut u);
        assert!(
            matches!(&u.phase, Phase::Failed { offer: Some(_), .. }),
            "{:?}",
            u.phase
        );
        assert_eq!(
            std::fs::read_dir(tmp.path()).unwrap().count(),
            0,
            "什麼都沒留下"
        );
        assert!(!u.install());
        assert!(rec.0.lock().unwrap().is_empty());
    }
}
