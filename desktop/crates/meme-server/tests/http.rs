use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use meme_core::model::{
    Change, DeviceId, Lamport, MediaKind, MemeFacts, MemeId, Op, PHash, Seq, Sha256, Source, Time,
};
use meme_core::pairing::{self, PairingPayload, QR_TTL};
use meme_core::store::Store;
use meme_core::sync::{self, ErrorBody, Peer, Status, SyncError, SyncOptions};
use meme_core::token::{self, DeviceToken, PairSecret, Pin};
use meme_server::client::{self, HttpPeer};
use meme_server::server::{self, Host};
use ureq::Agent;

struct TestServer {
    _rt: tokio::runtime::Runtime,
    addr: SocketAddr,
    url: String,
    log: Arc<Mutex<Vec<String>>>,
    wakes: Arc<AtomicUsize>,
    dir: tempfile::TempDir,
}

impl TestServer {
    fn start() -> TestServer {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::init(dir.path()).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let host = Host::with_wake(
            store,
            Box::new(move |l| sink.lock().unwrap().push(l.to_string())),
            Box::new(move || {
                woken.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        rt.spawn(server::serve(vec![listener], host));
        TestServer {
            _rt: rt,
            addr,
            url: format!("http://{addr}"),
            log,
            wakes,
            dir,
        }
    }

    fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }

    /// 另一個連線開同一個庫，就像另一個行程跑 `meme pair-pin`。
    fn pin(&self) -> Pin {
        let mut side = Store::open(self.dir.path()).unwrap();
        token::new_pin(&mut side, Time::now()).unwrap().0
    }

    /// 同上，像 GUI 在設定頁顯示配對 QR 碼。
    fn qr(&self) -> PairingPayload {
        let mut side = Store::open(self.dir.path()).unwrap();
        pairing::issue_payload(&mut side, "測試電腦", vec![self.addr], None, QR_TTL).unwrap()
    }

    fn pair(&self, client: &Store) -> DeviceToken {
        let resp = client::pair(
            &self.url,
            &PairSecret::Pin(self.pin()),
            client.device(),
            "測試手機",
        )
        .unwrap();
        resp.token.parse().unwrap()
    }

    fn logged(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn raw() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

fn error_code(resp: &mut ureq::http::Response<ureq::Body>) -> String {
    resp.body_mut().read_json::<ErrorBody>().unwrap().error
}

fn lib() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::init(tmp.path()).unwrap();
    (tmp, store)
}

fn add_with_blob(store: &mut Store, bytes: &[u8]) -> MemeId {
    let sha = Sha256::of(bytes);
    let id = MemeId::generate();
    store
        .record(
            Op::AddMeme(MemeFacts {
                id,
                sha256: sha,
                phash: PHash(0),
                kind: MediaKind::Gif,
                width: 1,
                height: 1,
                bytes: bytes.len() as u64,
                added_at: Time(1),
                source: Source::Clipboard,
                derived_from: None,
            }),
            Time(1),
        )
        .unwrap();
    write_file(&store.blob_path(&sha, MediaKind::Gif), bytes);
    id
}

fn write_file(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn requests_without_a_valid_token_get_401_and_are_logged_with_the_ip() {
    let srv = TestServer::start();
    let mut resp = raw()
        .get(format!("{}/changes?since=0", srv.url))
        .call()
        .unwrap();
    assert_eq!(resp.status(), 401);
    assert_eq!(error_code(&mut resp), "unauthorized");
    let bogus = DeviceToken::generate();
    let resp = raw()
        .get(format!("{}/blobs/missing", srv.url))
        .header("Authorization", format!("Bearer {bogus}"))
        .call()
        .unwrap();
    assert_eq!(resp.status(), 401, "沒配對過的權杖也一樣");
    let lines = srv.logged();
    assert_eq!(
        lines
            .iter()
            .filter(|l| *l == "unpaired device from 127.0.0.1")
            .count(),
        2,
        "{lines:?}"
    );
}

#[test]
fn status_is_public_but_only_paired_devices_see_the_log_position() {
    let srv = TestServer::start();
    let mut resp = raw().get(format!("{}/status", srv.url)).call().unwrap();
    let st: Status = resp.body_mut().read_json().unwrap();
    assert!(!st.paired);
    assert_eq!((st.head, st.have_from_you), (None, None));
    assert_eq!(st.protocol, sync::PROTOCOL);

    let (_t, phone) = lib();
    let token = srv.pair(&phone);
    let st = HttpPeer::new(&srv.url, &token).status().unwrap();
    assert!(st.paired);
    assert_eq!(st.have_from_you, Some(Seq(0)));
}

#[test]
fn wrong_pins_are_refused_and_a_used_pin_cannot_pair_a_second_device() {
    let srv = TestServer::start();
    let (_t, phone) = lib();
    let pin = PairSecret::Pin(srv.pin());
    let PairSecret::Pin(right) = &pin else {
        unreachable!()
    };
    let wrong: Pin = format!(
        "{:06}",
        (right.as_str().parse::<u32>().unwrap() + 1) % 1_000_000
    )
    .parse()
    .unwrap();
    let err = client::pair(&srv.url, &PairSecret::Pin(wrong), phone.device(), "x").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("wrong_pin")),
        "{err:?}"
    );
    let ok = client::pair(&srv.url, &pin, phone.device(), "x").unwrap();
    assert!(ok.token.parse::<DeviceToken>().is_ok());
    let other: DeviceId = "phone-2".parse().unwrap();
    let err = client::pair(&srv.url, &pin, &other, "y").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("no_pin")),
        "{err:?}"
    );
    let resp = raw()
        .post(format!("{}/pair", srv.url))
        .send_json(serde_json::json!({"pin": "12ab56", "device": "phone-3", "name": ""}))
        .unwrap();
    assert_eq!(
        resp.status(),
        400,
        "不是 6 個數字的 PIN 是壞請求，不算一次猜錯"
    );
    assert!(
        srv.logged()
            .iter()
            .any(|l| l.starts_with("pair refused from 127.0.0.1: wrong_pin"))
    );
}

#[test]
fn a_scanned_qr_code_pairs_like_a_pin_and_the_token_reads_changes() {
    let srv = TestServer::start();
    let (_t, mut phone) = lib();
    add_with_blob(&mut phone, b"GIF89a qr phone");
    let scanned = PairingPayload::decode(&srv.qr().encode(), Time::now()).unwrap();
    assert_eq!(scanned.addrs, vec![srv.addr]);
    let secret = PairSecret::PairToken(scanned.pair_token);
    let resp = client::pair(&srv.url, &secret, phone.device(), "掃 QR 的手機").unwrap();
    let token: DeviceToken = resp.token.parse().unwrap();

    let mut changes = raw()
        .get(format!("{}/changes?since=0", srv.url))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .unwrap();
    assert_eq!(changes.status(), 200, "QR 換到的權杖跟 PIN 換到的一樣能拉");
    let page: sync::Page = changes.body_mut().read_json().unwrap();
    assert!(page.changes.is_empty() && !page.more);

    let report = sync::run(
        &mut phone,
        &mut HttpPeer::new(&srv.url, &token),
        SyncOptions::default(),
    )
    .unwrap();
    assert_eq!((report.pushed, report.blobs_up), (1, 1));

    let other: DeviceId = "phone-2".parse().unwrap();
    let err = client::pair(&srv.url, &secret, &other, "y").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("pair_token_invalid")),
        "同一個 QR 碼不能再配第二台：{err:?}"
    );
    assert!(
        srv.logged()
            .iter()
            .any(|l| l.starts_with("pair refused from 127.0.0.1: pair_token_invalid"))
    );
}

#[test]
fn an_expired_qr_code_is_refused_with_its_own_code() {
    let srv = TestServer::start();
    let mut side = Store::open(srv.dir.path()).unwrap();
    let payload = pairing::issue_payload(
        &mut side,
        "測試電腦",
        vec![srv.addr],
        None,
        std::time::Duration::from_millis(1),
    )
    .unwrap();
    drop(side);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let (_t, phone) = lib();
    let secret = PairSecret::PairToken(payload.pair_token);
    let err = client::pair(&srv.url, &secret, phone.device(), "x").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("pair_token_expired")),
        "{err:?}"
    );
    let err = client::pair(&srv.url, &secret, phone.device(), "x").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("pair_token_invalid")),
        "過期的碼被看過一次就丟掉：{err:?}"
    );
}

#[test]
fn a_pair_request_must_carry_exactly_one_well_formed_secret() {
    let srv = TestServer::start();
    let bodies = [
        serde_json::json!({"device": "phone-1", "name": ""}),
        serde_json::json!({"pin": "123456", "pair_token": "fake-pair-token-for-tests", "device": "phone-1", "name": ""}),
        serde_json::json!({"pair_token": "short", "device": "phone-1", "name": ""}),
    ];
    for body in bodies {
        let mut resp = raw()
            .post(format!("{}/pair", srv.url))
            .send_json(&body)
            .unwrap();
        assert_eq!(resp.status(), 400, "{body}");
        assert_eq!(error_code(&mut resp), "bad_request", "{body}");
    }
}

#[test]
fn a_full_round_over_http_matches_dumps_and_moves_blobs_both_ways() {
    let srv = TestServer::start();
    let host_meme = {
        let mut side = Store::open(srv.dir.path()).unwrap();
        let id = add_with_blob(&mut side, b"GIF89a host");
        write_file(&side.thumb_path(&Sha256::of(b"GIF89a host")), b"thumb");
        side.record(
            Op::TagAdd {
                id,
                tag: "加班".parse().unwrap(),
            },
            Time(2),
        )
        .unwrap();
        id
    };
    let (_t, mut phone) = lib();
    add_with_blob(&mut phone, b"GIF89a phone");
    let token = srv.pair(&phone);
    let mut peer = HttpPeer::new(&srv.url, &token);
    let report = sync::run(&mut phone, &mut peer, SyncOptions::default()).unwrap();
    assert_eq!(
        (
            report.pulled_new,
            report.pushed,
            report.blobs_down,
            report.thumbs_down,
            report.blobs_up
        ),
        (2, 1, 1, 1, 1),
        "{report:?}"
    );
    let host = Store::open(srv.dir.path()).unwrap();
    assert_eq!(sync::dump(&host).unwrap(), sync::dump(&phone).unwrap());
    assert!(
        phone
            .meme(host_meme)
            .unwrap()
            .unwrap()
            .tags
            .contains(&"加班".parse().unwrap())
    );
    assert_eq!(
        std::fs::read(host.blob_path(&Sha256::of(b"GIF89a phone"), MediaKind::Gif)).unwrap(),
        b"GIF89a phone"
    );
}

#[test]
fn blobs_carry_the_sha256_as_etag_and_answer_304_to_it() {
    let srv = TestServer::start();
    let sha = {
        let mut side = Store::open(srv.dir.path()).unwrap();
        add_with_blob(&mut side, b"GIF89a etag");
        Sha256::of(b"GIF89a etag")
    };
    let (_t, phone) = lib();
    let auth = format!("Bearer {}", srv.pair(&phone));
    let url = format!("{}/blob/{sha}", srv.url);
    let mut resp = raw()
        .get(&url)
        .header("Authorization", &auth)
        .call()
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["etag"], format!("\"{sha}\"").as_str());
    assert_eq!(resp.headers()["content-type"], "image/gif");
    assert_eq!(resp.body_mut().read_to_vec().unwrap(), b"GIF89a etag");
    let resp = raw()
        .get(&url)
        .header("Authorization", &auth)
        .header("If-None-Match", format!("\"{sha}\""))
        .call()
        .unwrap();
    assert_eq!(resp.status(), 304);
    let resp = raw()
        .get(format!("{}/blob/{}", srv.url, "0".repeat(64)))
        .header("Authorization", &auth)
        .call()
        .unwrap();
    assert_eq!(resp.status(), 404);
    let resp = raw()
        .get(format!("{}/blob/..%2F..%2Flibrary.sqlite", srv.url))
        .header("Authorization", &auth)
        .call()
        .unwrap();
    assert_eq!(resp.status(), 400, "不是 sha256 的路徑在邊界就擋下");
}

fn change(device: &DeviceId, seq: u64) -> Change {
    Change {
        seq: Seq(seq),
        device: device.clone(),
        lamport: Lamport(seq),
        at: Time(0),
        op: Op::Delete {
            id: MemeId::from_parts(1, 1),
        },
    }
}

#[test]
fn bad_pushes_get_the_right_status_and_nothing_is_stored() {
    let srv = TestServer::start();
    let (_t, phone) = lib();
    let auth = format!("Bearer {}", srv.pair(&phone));
    let post = |body: Vec<u8>| {
        raw()
            .post(format!("{}/changes", srv.url))
            .header("Authorization", &auth)
            .header("Content-Type", "application/json")
            .send(&body[..])
            .unwrap()
    };
    let other: DeviceId = "someone-else".parse().unwrap();
    let forged = serde_json::to_vec(&sync::PushRequest {
        changes: vec![change(&other, 1)],
    })
    .unwrap();
    let mut resp = post(forged);
    assert_eq!(
        (resp.status().as_u16(), error_code(&mut resp)),
        (403, "forbidden".into())
    );

    let many: Vec<Change> = (1..=sync::PAGE_MAX as u64 + 1)
        .map(|s| change(phone.device(), s))
        .collect();
    let mut resp = post(serde_json::to_vec(&sync::PushRequest { changes: many }).unwrap());
    assert_eq!(
        (resp.status().as_u16(), error_code(&mut resp)),
        (413, "too_many".into())
    );

    let mut resp = post(vec![b' '; server::CHANGES_BODY_MAX + 1]);
    assert_eq!(
        (resp.status().as_u16(), error_code(&mut resp)),
        (413, "too_large".into())
    );

    let mut resp = post(b"{\"changes\": [".to_vec());
    assert_eq!(
        (resp.status().as_u16(), error_code(&mut resp)),
        (400, "bad_request".into())
    );

    let host = Store::open(srv.dir.path()).unwrap();
    assert_eq!(sync::head(&host).unwrap(), sync::LogPos(0));
}

#[test]
fn an_uploaded_blob_must_hash_to_its_name() {
    let srv = TestServer::start();
    let (_t, mut phone) = lib();
    add_with_blob(&mut phone, b"GIF89a mine");
    let token = srv.pair(&phone);
    let mut peer = HttpPeer::new(&srv.url, &token);
    let mine = sync::own_changes_after(&phone, Seq(0), 10).unwrap();
    peer.push(&mine).unwrap();
    let sha = Sha256::of(b"GIF89a mine");
    let err = peer.put_blob(&sha, b"GIF89a fake").unwrap_err();
    assert!(
        matches!(&err, SyncError::BadRequest(m) if m.starts_with("hash_mismatch")),
        "{err:?}"
    );
    assert_eq!(peer.missing_blobs().unwrap(), vec![sha]);
    peer.put_blob(&sha, b"GIF89a mine").unwrap();
    assert!(peer.missing_blobs().unwrap().is_empty());
}

#[test]
fn a_cursor_beyond_the_safe_range_is_a_bad_request_not_a_server_error() {
    let srv = TestServer::start();
    let (_t, phone) = lib();
    let auth = format!("Bearer {}", srv.pair(&phone));
    let mut resp = raw()
        .get(format!("{}/changes?since={}", srv.url, u64::MAX))
        .header("Authorization", &auth)
        .call()
        .unwrap();
    assert_eq!(
        (resp.status().as_u16(), error_code(&mut resp)),
        (400, "bad_request".into())
    );
}

#[test]
fn status_and_pair_responses_carry_the_computer_name() {
    let srv = TestServer::start();
    Store::open(srv.dir.path())
        .unwrap()
        .set_display_name("客廳電腦")
        .unwrap();
    let mut resp = raw().get(format!("{}/status", srv.url)).call().unwrap();
    let st: Status = resp.body_mut().read_json().unwrap();
    assert!(!st.paired);
    assert_eq!(st.name.as_deref(), Some("客廳電腦"), "還沒配對就看得到名稱");
    let (_t, phone) = lib();
    let paired = client::pair(
        &srv.url,
        &PairSecret::Pin(srv.pin()),
        phone.device(),
        "手機",
    )
    .unwrap();
    assert_eq!(paired.name.as_deref(), Some("客廳電腦"));
}

#[test]
fn an_ip_that_keeps_guessing_wrong_gets_429_even_with_a_right_secret() {
    use meme_server::throttle::PAIR_IP_MAX_FAILURES;
    let srv = TestServer::start();
    let (_t, phone) = lib();
    for i in 0..PAIR_IP_MAX_FAILURES {
        let guess = PairSecret::PairToken(pairing::PairToken::generate());
        let err = client::pair(&srv.url, &guess, phone.device(), "x").unwrap_err();
        assert!(
            matches!(&err, SyncError::Forbidden(m) if m.starts_with("pair_token_invalid")),
            "第 {i} 次：{err:?}"
        );
    }
    let right = PairSecret::PairToken(srv.qr().pair_token);
    let mut resp = raw()
        .post(format!("{}/pair", srv.url))
        .send_json(sync::PairRequest::new(&right, phone.device().clone(), "x"))
        .unwrap();
    assert_eq!(resp.status(), 429);
    let wait: u64 = resp.headers()["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=600).contains(&wait), "{wait}");
    assert_eq!(error_code(&mut resp), "too_many_attempts");
    assert!(
        srv.logged()
            .iter()
            .any(|l| l == "pair throttled from 127.0.0.1")
    );
    let mut side = Store::open(srv.dir.path()).unwrap();
    assert!(
        token::redeem(&mut side, &right, phone.device(), "x", Time::now()).is_ok(),
        "被擋下的請求沒有用掉那張 QR 碼"
    );
}

#[test]
fn not_having_a_pin_waiting_is_not_counted_as_a_guess() {
    use meme_server::throttle::PAIR_IP_MAX_FAILURES;
    let srv = TestServer::start();
    let (_t, phone) = lib();
    let digits: Pin = "123456".parse().unwrap();
    for _ in 0..PAIR_IP_MAX_FAILURES + 2 {
        let err = client::pair(
            &srv.url,
            &PairSecret::Pin(digits.clone()),
            phone.device(),
            "x",
        )
        .unwrap_err();
        assert!(
            matches!(&err, SyncError::Forbidden(m) if m.starts_with("no_pin")),
            "{err:?}"
        );
    }
    let paired = client::pair(&srv.url, &PairSecret::Pin(srv.pin()), phone.device(), "x");
    assert!(paired.is_ok(), "{paired:?}");
}

/// 1×1 的 GIF：解得開，電腦才做得出縮圖。
const TINY_GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0xff, 0xff, 0xff,
    0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
];

#[test]
fn what_a_phone_brings_wakes_the_computer_and_its_pictures_get_thumbnails() {
    let srv = TestServer::start();
    let (_t, mut phone) = lib();
    let token = srv.pair(&phone);
    let mut peer = HttpPeer::new(&srv.url, &token);
    sync::run(&mut phone, &mut peer, SyncOptions::default()).unwrap();
    assert_eq!(srv.wakes(), 0, "沒有新東西不該叫醒電腦");

    add_with_blob(&mut phone, TINY_GIF);
    sync::run(&mut phone, &mut peer, SyncOptions::default()).unwrap();
    assert!(
        srv.wakes() >= 2,
        "新的 Change 與原圖各叫醒一次，實際 {}",
        srv.wakes()
    );
    let host = Store::open(srv.dir.path()).unwrap();
    assert!(
        host.thumb_path(&Sha256::of(TINY_GIF)).is_file(),
        "手機傳來的原圖，電腦要自己做縮圖"
    );
    assert!(
        srv.logged().iter().any(|l| l.contains("received")),
        "{:?}",
        srv.logged()
    );

    let before = srv.wakes();
    sync::run(&mut phone, &mut peer, SyncOptions::default()).unwrap();
    assert_eq!(srv.wakes(), before, "重跑一輪全是重複，不該再叫醒");
}
