//! 背景的三件事：內嵌的同步伺服器（手機經 VPN 來同步）、OCR 補跑、雲端推送。都在自己的執行緒，用自己的 `Store`。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use meme_core::cloud::mailbox;
use meme_core::cloud::s3::S3Remote;
use meme_core::cloud::{CloudConfig, ObjectKey, Remote};
use meme_core::store::Store;
use meme_server::{bind, server};

/// 一次性的背景工作，結果在某一格畫面收。
pub struct Task<R> {
    rx: Receiver<R>,
}

impl<R: Send + 'static> Task<R> {
    pub fn spawn(ctx: &egui::Context, work: impl FnOnce() -> R + Send + 'static) -> Task<R> {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        Task { rx }
    }

    pub fn poll(&self) -> Option<R> {
        self.rx.try_recv().ok()
    }
}

/// 伺服器綁哪裡。預設照 M5 的規則只綁私有網段（VPN 優先）；測試與截圖只綁本機或不開。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Lan,
    LocalOnly,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerState {
    Off,
    Running(Vec<SocketAddr>),
    Failed(String),
}

pub struct Server {
    pub state: ServerState,
    /// 伺服器的紀錄（例如沒配對的裝置來敲門），最多留 30 行。
    pub log: Arc<Mutex<Vec<String>>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

const LOG_LINES: usize = 30;

impl Server {
    pub fn off() -> Server {
        Server::failed_or_off(ServerState::Off, Arc::new(Mutex::new(Vec::new())))
    }

    fn failed_or_off(state: ServerState, log: Arc<Mutex<Vec<String>>>) -> Server {
        Server {
            state,
            log,
            stop: None,
            thread: None,
        }
    }

    /// 開伺服器，等到每個位址都綁好（或失敗）才回來。`port` 給 0 是讓系統挑（測試用）。
    /// `wake`：手機推來新的 `Change` 或原圖時，在伺服器的執行緒上呼叫。
    pub fn start(
        dir: &Path,
        binding: Binding,
        port: u16,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Server {
        let log = Arc::new(Mutex::new(Vec::new()));
        let ips: Vec<IpAddr> = match binding {
            Binding::Off => return Server::off(),
            Binding::LocalOnly => vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            Binding::Lan => match bind::local_lan_addrs() {
                Ok(ips) if !ips.is_empty() => ips,
                Ok(_) => {
                    return Server::failed_or_off(
                        ServerState::Failed(
                            "找不到區網或 VPN 的位址，手機暫時連不到這台電腦".into(),
                        ),
                        log,
                    );
                }
                Err(e) => {
                    return Server::failed_or_off(
                        ServerState::Failed(format!("讀不到網路位址：{e}")),
                        log,
                    );
                }
            },
        };
        let store = match Store::open(dir) {
            Ok(s) => s,
            Err(e) => {
                return Server::failed_or_off(ServerState::Failed(e.to_string()), log);
            }
        };
        let sink = log.clone();
        let host = server::Host::with_wake(
            store,
            Box::new(move |line| {
                let mut l = sink.lock().unwrap_or_else(|e| e.into_inner());
                l.push(line.to_string());
                let over = l.len().saturating_sub(LOG_LINES);
                l.drain(..over);
            }),
            Box::new(move || wake()),
        );
        let (tx, rx) = mpsc::channel::<Result<Vec<SocketAddr>, String>>();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("meme-server".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string()));
                        return;
                    }
                };
                rt.block_on(async move {
                    let stop_rx = stop_rx;
                    let mut listeners = Vec::new();
                    let mut addrs = Vec::new();
                    for ip in ips {
                        match tokio::net::TcpListener::bind((ip, port)).await {
                            Ok(l) => {
                                if let Ok(a) = l.local_addr() {
                                    addrs.push(a);
                                }
                                listeners.push(l);
                            }
                            Err(e) => {
                                let _ = tx.send(Err(format!("{ip}:{port} 綁不上：{e}")));
                                return;
                            }
                        }
                    }
                    let _ = tx.send(Ok(addrs));
                    tokio::spawn(server::serve(listeners, host));
                    let _ = stop_rx.await;
                });
                // 收掉執行環境就關掉所有監聽與連線；正在傳的同步請求最多等 2 秒。
                rt.shutdown_timeout(Duration::from_secs(2));
            });
        let thread = match spawned {
            Ok(t) => t,
            Err(e) => return Server::failed_or_off(ServerState::Failed(e.to_string()), log),
        };
        let state = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(addrs)) => ServerState::Running(addrs),
            Ok(Err(e)) => ServerState::Failed(e),
            Err(_) => ServerState::Failed("同步伺服器沒有在 5 秒內開好".into()),
        };
        Server {
            state,
            log,
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }

    /// 關掉伺服器並等執行緒結束；之後狀態是 `Off`。重複呼叫沒事。
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.state = ServerState::Off;
    }

    pub fn last_log(&self) -> Option<String> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .cloned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 雲端：測試連線。用一個不存在的 key 問 HEAD，金鑰或儲存桶不對會在這裡報錯，對了回 `Ok`。
pub fn cloud_test(config: &CloudConfig) -> Result<(), String> {
    let remote = S3Remote::new(config).map_err(|e| e.to_string())?;
    let key = ObjectKey::new("memelib-connection-test").map_err(|e| e.to_string())?;
    remote.head(&key).map(|_| ()).map_err(|e| e.to_string())
}

/// 雲端：把新的改動與圖推上去，再收手機放在信箱裡的。回傳一行摘要。
pub fn cloud_sync(dir: &Path, config: &CloudConfig) -> Result<String, String> {
    let remote = S3Remote::new(config).map_err(|e| e.to_string())?;
    let mut store = Store::open(dir).map_err(|e| e.to_string())?;
    let pushed = mailbox::push(&remote, &store).map_err(|e| e.to_string())?;
    let collected = mailbox::collect_inbox(&remote, &mut store).map_err(|e| e.to_string())?;
    Ok(format!(
        "推上 {} 筆改動、{} 張圖；從手機收進 {} 筆",
        pushed.changes, pushed.blobs_uploaded, collected.applied
    ))
}

/// 「重建縮圖」：每張照原圖重做縮圖。回傳重做了幾張；原圖不在的（清過回收區）跳過。
pub fn rebuild_thumbs(dir: &Path, items: &[crate::catalog::Item]) -> Result<usize, String> {
    let store = Store::open(dir).map_err(|e| e.to_string())?;
    let mut n = 0;
    for it in items {
        if meme_core::ingest::rebuild_thumb(&store, &it.facts.sha256, it.facts.kind)
            .map_err(|e| format!("縮圖重建到一半失敗：{e}"))?
        {
            n += 1;
        }
    }
    Ok(n)
}

/// 分享連結：7 天有效的預簽網址。只在本機算簽章，不連網。
pub fn share_url(
    config: &CloudConfig,
    sha256: &meme_core::model::Sha256,
) -> Result<String, String> {
    let remote = S3Remote::new(config).map_err(|e| e.to_string())?;
    mailbox::share_url(&remote, sha256, mailbox::SHARE_TTL).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn local_only_server_answers_status_on_localhost() {
        let (tmp, _store, _) = crate::catalog::tests::library(1);
        let server = Server::start(tmp.path(), Binding::LocalOnly, 0, Arc::new(|| {}));
        let ServerState::Running(addrs) = &server.state else {
            panic!("伺服器沒開起來：{:?}", server.state);
        };
        assert_eq!(addrs.len(), 1);
        assert!(addrs[0].ip().is_loopback(), "只綁本機");
        let mut conn = std::net::TcpStream::connect(addrs[0]).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(
            conn,
            "GET /status HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        conn.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }

    #[test]
    fn a_stopped_server_no_longer_accepts_connections() {
        let (tmp, _store, _) = crate::catalog::tests::library(1);
        let mut server = Server::start(tmp.path(), Binding::LocalOnly, 0, Arc::new(|| {}));
        let ServerState::Running(addrs) = server.state.clone() else {
            panic!("伺服器沒開起來：{:?}", server.state);
        };
        assert!(
            std::net::TcpStream::connect(addrs[0]).is_ok(),
            "開著時連得上"
        );
        server.stop();
        assert_eq!(server.state, ServerState::Off);
        assert!(
            std::net::TcpStream::connect_timeout(&addrs[0], Duration::from_secs(2)).is_err(),
            "關掉之後連不上"
        );
        server.stop();
    }

    #[test]
    fn off_means_no_server() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            Server::start(tmp.path(), Binding::Off, 0, Arc::new(|| {})).state,
            ServerState::Off
        );
    }

    #[test]
    fn a_missing_library_is_a_failure_not_a_crash() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            Server::start(
                &tmp.path().join("沒有這個庫"),
                Binding::LocalOnly,
                0,
                Arc::new(|| {})
            )
            .state,
            ServerState::Failed(_)
        ));
    }
}
