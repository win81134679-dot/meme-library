use std::process::Command;

fn meme(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_meme"))
        .args(args)
        .output()
        .expect("跑得起 meme.exe")
}

#[test]
fn version_prints_the_workspace_version() {
    let out = meme(&["--version".as_ref()]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("meme {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn init_twice_keeps_the_same_library() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("梗圖庫");
    let run = || {
        let out = meme(&["init".as_ref(), "--library".as_ref(), lib.as_os_str()]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let first = run();
    assert!(first.contains("裝置："), "{first}");
    assert_eq!(run(), first, "重跑 init 是同一個庫、同一個裝置 id");
    assert!(
        lib.join("library.sqlite").is_file()
            && lib.join("blobs").is_dir()
            && lib.join("thumbs").is_dir()
    );
}

#[test]
fn init_into_a_file_path_fails_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("不是資料夾.txt");
    std::fs::write(&file, "x").unwrap();
    let out = meme(&["init".as_ref(), "--library".as_ref(), file.as_os_str()]);
    assert!(!out.status.success());
    assert!(!out.stderr.is_empty());
}

fn write_png(path: &std::path::Path, seed: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let img = image::RgbaImage::from_fn(300, 200, |x, y| {
        let on = (x / 50 + y / 40 + u32::from(seed)) % 2 == 0;
        if on {
            image::Rgba([220, 80, 40 + seed, 255])
        } else {
            image::Rgba([20, 60, 120, 255])
        }
    });
    img.save(path).unwrap();
}

fn add(lib: &std::path::Path, paths: &[&std::path::Path]) -> std::process::Output {
    let mut args: Vec<&std::ffi::OsStr> = vec!["add".as_ref()];
    args.extend(paths.iter().map(|p| p.as_os_str()));
    args.extend(["--library".as_ref(), lib.as_os_str()]);
    meme(&args)
}

fn count_files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| if p.is_dir() { count_files(&p) } else { 1 })
        .sum()
}

#[test]
fn add_folder_recurses_skips_non_images_and_rerun_is_all_duplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = (tmp.path().join("庫"), tmp.path().join("來源"));
    write_png(&src.join("a.png"), 0);
    write_png(&src.join("深一層").join("b.PNG"), 1);
    std::fs::write(src.join("筆記.txt"), "不是圖").unwrap();

    let first = add(&lib, &[&src]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        String::from_utf8_lossy(&first.stdout)
            .contains("新增 2 張，重複 0，相似 0，略過 1 個非圖檔"),
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );
    let blobs = count_files(&lib.join("blobs"));
    assert_eq!((blobs, count_files(&lib.join("thumbs"))), (2, 2));

    let second = add(&lib, &[&src]);
    assert!(second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("新增 0 張，重複 2，相似 0"),
        "{}",
        String::from_utf8_lossy(&second.stdout)
    );
    assert_eq!(count_files(&lib.join("blobs")), blobs);
}

#[test]
fn explicit_non_image_file_is_skipped_and_missing_path_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("庫");
    let txt = tmp.path().join("a.txt");
    std::fs::write(&txt, "x").unwrap();
    let skipped = add(&lib, &[&txt]);
    assert!(skipped.status.success());
    assert!(String::from_utf8_lossy(&skipped.stdout).contains("略過 1 個非圖檔"));

    let missing = add(&lib, &[&tmp.path().join("不存在.png")]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stdout).contains("失敗 1"));
}

#[test]
fn five_processes_adding_the_same_file_at_once_store_it_once() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("庫");
    let file = tmp.path().join("x.png");
    write_png(&file, 3);
    assert!(
        meme(&["init".as_ref(), "--library".as_ref(), lib.as_os_str()])
            .status
            .success()
    );

    let children: Vec<_> = (0..5)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_meme"))
                .args([
                    "add".as_ref(),
                    file.as_os_str(),
                    "--library".as_ref(),
                    lib.as_os_str(),
                ])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let outputs: Vec<_> = children
        .into_iter()
        .map(|c| c.wait_with_output().unwrap())
        .collect();
    for out in &outputs {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let added: usize = outputs
        .iter()
        .filter(|o| String::from_utf8_lossy(&o.stdout).contains("新增 1 張"))
        .count();
    assert_eq!(added, 1, "只有一個行程算新增，其餘是重複");
    assert_eq!(count_files(&lib.join("blobs")), 1);
}

#[test]
fn clipboard_flag_conflicts_with_paths() {
    let out = meme(&["add".as_ref(), "--clipboard".as_ref(), "x.png".as_ref()]);
    assert!(!out.status.success());
}

#[test]
fn serve_refuses_to_bind_every_interface() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("庫");
    assert!(
        meme(&["init".as_ref(), "--library".as_ref(), lib.as_os_str()])
            .status
            .success()
    );
    let out = meme(&[
        "serve".as_ref(),
        "--library".as_ref(),
        lib.as_os_str(),
        "--bind".as_ref(),
        "0.0.0.0".as_ref(),
        "--port".as_ref(),
        "0".as_ref(),
    ]);
    assert!(!out.status.success(), "綁 0.0.0.0 要失敗而不是開起來");
    assert!(String::from_utf8_lossy(&out.stderr).contains("0.0.0.0"));
}

#[test]
fn dump_of_a_new_library_is_only_the_header() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("庫");
    assert!(
        meme(&["init".as_ref(), "--library".as_ref(), lib.as_os_str()])
            .status
            .success()
    );
    let out = meme(&["dump".as_ref(), "--library".as_ref(), lib.as_os_str()]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "{\"changes\":0,\"memes\":0,\"pending\":0}\n"
    );
}

#[test]
fn dump_into_a_closed_pipe_exits_quietly() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("庫");
    assert!(
        meme(&["init".as_ref(), "--library".as_ref(), lib.as_os_str()])
            .status
            .success()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_meme"))
        .args(["dump".as_ref(), "--library".as_ref(), lib.as_os_str()])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && !stderr.contains("panicked"),
        "像 `meme dump | head -1` 那樣讀的一端先關掉：{:?} {stderr}",
        out.status
    );
}

fn run_ok(args: &[&std::ffi::OsStr]) -> String {
    let out = meme(args);
    assert!(
        out.status.success(),
        "{:?}：{}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn tag_note_search_and_untag_work_through_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("梗圖庫");
    let (a, b) = (tmp.path().join("a.png"), tmp.path().join("b.png"));
    write_png(&a, 1);
    write_png(&b, 30);
    assert!(add(&lib, &[&a, &b]).status.success());
    let l = lib.as_os_str();

    let ids_json = run_ok(&[
        "search".as_ref(),
        "備註".as_ref(),
        "--json".as_ref(),
        "--library".as_ref(),
        l,
    ]);
    assert_eq!(ids_json.trim(), "[]", "還沒有任何備註時什麼都找不到");

    let status = run_ok(&["ocr".as_ref(), "--status".as_ref(), "--library".as_ref(), l]);
    assert!(status.starts_with("pending 2，有字 0，沒字 0"), "{status}");

    let db = library_ids(&lib);
    assert_eq!(db.len(), 2);
    let (first, second) = (db[0].as_str(), db[1].as_str());

    run_ok(&[
        "note".as_ref(),
        first.as_ref(),
        "週五還在加班".as_ref(),
        "--library".as_ref(),
        l,
    ]);
    run_ok(&[
        "tag".as_ref(),
        second.as_ref(),
        "LOL".as_ref(),
        "心累".as_ref(),
        "--library".as_ref(),
        l,
    ]);

    let by_note = run_ok(&[
        "search".as_ref(),
        "加".as_ref(),
        "--json".as_ref(),
        "--library".as_ref(),
        l,
    ]);
    let hits: serde_json::Value = serde_json::from_str(&by_note).unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["id"], first);
    assert_eq!(hits[0]["matches"][0]["field"], "note");
    assert_eq!(hits[0]["matches"][0]["snippet"]["text"], "週五還在加班");

    let by_tag = run_ok(&["search".as_ref(), "#lol".as_ref(), "--library".as_ref(), l]);
    assert!(
        by_tag.contains(second) && by_tag.contains("標籤（完全相同）"),
        "{by_tag}"
    );
    assert!(by_tag.contains("找到 1 張"), "{by_tag}");

    let tags = run_ok(&["tags".as_ref(), "--library".as_ref(), l]);
    assert!(tags.contains("LOL") && tags.contains("心累"), "{tags}");

    run_ok(&[
        "untag".as_ref(),
        second.as_ref(),
        "lol".as_ref(),
        "--library".as_ref(),
        l,
    ]);
    let after = run_ok(&["search".as_ref(), "#lol".as_ref(), "--library".as_ref(), l]);
    assert!(after.contains("找到 0 張"), "{after}");

    let bad = meme(&[
        "tag".as_ref(),
        "不是id".as_ref(),
        "x".as_ref(),
        "--library".as_ref(),
        l,
    ]);
    assert!(!bad.status.success() && !bad.stderr.is_empty());
}

/// 背景的 `meme serve`。stdout 要一直有人接著，不然它下一次印東西就會當成 `| head` 而結束；
/// 測試失敗也一定關掉行程。
struct Served {
    child: std::process::Child,
    _stdout: std::io::BufReader<std::process::ChildStdout>,
    url: String,
}

impl Served {
    fn start(lib: &std::path::Path) -> Served {
        use std::io::BufRead;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
            .to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_meme"))
            .args([
                "serve".as_ref(),
                "--library".as_ref(),
                lib.as_os_str(),
                "--bind".as_ref(),
                "127.0.0.1".as_ref(),
                "--port".as_ref(),
                port.as_ref(),
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut first = String::new();
        stdout.read_line(&mut first).unwrap();
        let url = format!("http://127.0.0.1:{port}");
        assert_eq!(first.trim(), format!("listening on {url}"));
        Served {
            child,
            _stdout: stdout,
            url,
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn an_added_meme_shows_in_dump_and_syncs_to_the_other_library() {
    let tmp = tempfile::tempdir().unwrap();
    let (pc, phone) = (tmp.path().join("電腦"), tmp.path().join("手機"));
    let (pc_png, phone_png) = (tmp.path().join("pc.png"), tmp.path().join("phone.png"));
    write_png(&pc_png, 1);
    write_png(&phone_png, 30);
    let sha = |p: &std::path::Path| meme_core::model::Sha256::of(&std::fs::read(p).unwrap());
    let (pc_sha, phone_sha) = (sha(&pc_png), sha(&phone_png));
    assert!(add(&pc, &[&pc_png]).status.success());
    assert!(add(&phone, &[&phone_png]).status.success());

    let dump =
        |lib: &std::path::Path| run_ok(&["dump".as_ref(), "--library".as_ref(), lib.as_os_str()]);
    let before = dump(&pc);
    let lines: Vec<&str> = before.lines().collect();
    assert_eq!(lines[0], "{\"changes\":1,\"memes\":1,\"pending\":0}");
    assert!(
        lines[1].contains(&format!("\"sha256\":\"{pc_sha}\""))
            && lines[1].contains("\"blob\":true"),
        "{before}"
    );

    let host = Served::start(&pc);
    let pin = run_ok(&["pair-pin".as_ref(), "--library".as_ref(), pc.as_os_str()]);
    let token = run_ok(&[
        "pair".as_ref(),
        "--library".as_ref(),
        phone.as_os_str(),
        "--peer".as_ref(),
        host.url.as_ref(),
        "--pin".as_ref(),
        pin.trim().as_ref(),
    ]);
    run_ok(&[
        "sync".as_ref(),
        "--library".as_ref(),
        phone.as_os_str(),
        "--peer".as_ref(),
        host.url.as_ref(),
        "--token".as_ref(),
        token.trim().as_ref(),
    ]);
    drop(host);

    let (pc_after, phone_after) = (dump(&pc), dump(&phone));
    assert_eq!(pc_after, phone_after, "同步完兩邊的 dump 逐字相同");
    assert!(
        pc_after.starts_with("{\"changes\":2,\"memes\":2,\"pending\":0}\n"),
        "{pc_after}"
    );
    for want in [pc_sha, phone_sha] {
        assert!(
            pc_after
                .lines()
                .any(|l| l.contains(&format!("\"sha256\":\"{want}\""))
                    && l.contains("\"blob\":true")),
            "兩張圖連原圖都要到對方：{want}\n{pc_after}"
        );
    }
}

/// `meme add` 不印 id，測試直接讀庫裡的 id 欄（唯讀）。
fn library_ids(lib: &std::path::Path) -> Vec<String> {
    let conn = rusqlite::Connection::open_with_flags(
        lib.join("library.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut stmt = conn.prepare("SELECT id FROM memes ORDER BY pos").unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_pair_qr_code_redeems_over_http_and_unpair_locks_the_device_out() {
    use meme_core::pairing::PairingPayload;
    use meme_core::sync::{LogPos, Peer, SyncError};
    use meme_core::token::{DeviceToken, PairSecret};
    use meme_server::client::{self, HttpPeer};

    let tmp = tempfile::tempdir().unwrap();
    let pc = tmp.path().join("電腦");
    run_ok(&["init".as_ref(), "--library".as_ref(), pc.as_os_str()]);
    let host = Served::start(&pc);
    let addr = host.url.trim_start_matches("http://").to_string();
    let lib =
        |cmd: &str| -> String { run_ok(&[cmd.as_ref(), "--library".as_ref(), pc.as_os_str()]) };
    assert_eq!(lib("devices").trim(), "還沒有配對的裝置");

    let printed = run_ok(&[
        "pair-qr".as_ref(),
        "--library".as_ref(),
        pc.as_os_str(),
        "--addr".as_ref(),
        addr.as_ref(),
        "--ascii".as_ref(),
    ]);
    let lines: Vec<&str> = printed.lines().collect();
    assert!(lines[0].starts_with("memelib:1:"), "{printed}");
    assert!(lines[1].starts_with("到期 "), "{printed}");
    assert!(lines.len() > 10, "--ascii 畫了 QR 碼：{printed}");
    let scanned = PairingPayload::decode(lines[0], meme_core::model::Time::now()).unwrap();
    assert_eq!(scanned.addrs, vec![addr.parse().unwrap()]);

    let phone: meme_core::model::DeviceId = "phone-qr".parse().unwrap();
    let secret = PairSecret::PairToken(scanned.pair_token.clone());
    let resp = client::pair(&host.url, &secret, &phone, "掃 QR 的手機").unwrap();
    let token: DeviceToken = resp.token.parse().unwrap();
    let mut peer = HttpPeer::new(&host.url, &token);
    let status = peer.status().unwrap();
    assert!(status.paired, "QR 換到的權杖有效");
    assert_eq!(status.device, resp.device);
    assert_eq!(
        (status.name.as_deref(), resp.name.as_deref()),
        (
            Some(scanned.pc_name.as_str()),
            Some(scanned.pc_name.as_str())
        ),
        "/status、配對回應、QR 碼裡的電腦名稱是同一個"
    );
    let err = client::pair(&host.url, &secret, &"phone-2".parse().unwrap(), "y").unwrap_err();
    assert!(
        matches!(&err, SyncError::Forbidden(m) if m.starts_with("pair_token_invalid")),
        "同一張 QR 碼不能配第二台：{err:?}"
    );

    let listed = lib("devices");
    assert!(
        listed.starts_with("phone-qr\t掃 QR 的手機\t配對於 剛剛\t最後同步 還沒同步過"),
        "{listed}"
    );
    let page = peer.pull(LogPos(0), 500).unwrap();
    assert!(!page.more);
    let listed = lib("devices");
    assert!(
        listed.contains("最後同步 剛剛"),
        "拉到底之後記下同步時間：{listed}"
    );

    let removed = run_ok(&[
        "unpair".as_ref(),
        "phone-qr".as_ref(),
        "--library".as_ref(),
        pc.as_os_str(),
    ]);
    assert!(
        removed.contains("掃 QR 的手機") && removed.contains("phone-qr"),
        "{removed}"
    );
    assert!(
        matches!(peer.pull(LogPos(0), 500), Err(SyncError::Unauthorized)),
        "撤銷後正在跑的伺服器立刻不認這個權杖"
    );
    assert!(!peer.status().unwrap().paired);
    assert_eq!(lib("devices").trim(), "還沒有配對的裝置");
    let again = meme(&[
        "unpair".as_ref(),
        "phone-qr".as_ref(),
        "--library".as_ref(),
        pc.as_os_str(),
    ]);
    assert!(!again.status.success(), "已經不在名單上的裝置回錯誤");
}
