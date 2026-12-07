//! 更新清單的驗簽、版本判斷、一天一次、下載核對。網路一律打本機的假伺服器。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

use base64::Engine as _;
use meme_core::model::Time;
use meme_core::update::{
    self, Asset, Manifest, Platform, Source, TrustedKey, UpdateError, Verdict, Version,
};

struct Vectors {
    key: TrustedKey,
    manifest: Vec<u8>,
    low_s: Vec<u8>,
    high_s: Vec<u8>,
    tampered: Vec<u8>,
    other_key: Vec<u8>,
    expect: serde_json::Value,
}

fn vectors() -> Vectors {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/update-vectors.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let b64 = |k: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(v[k].as_str().unwrap())
            .unwrap()
    };
    Vectors {
        key: TrustedKey::from_spki_base64(v["public_key"].as_str().unwrap()).unwrap(),
        manifest: b64("manifest"),
        low_s: v["signature_low_s"].as_str().unwrap().as_bytes().to_vec(),
        high_s: v["signature_high_s"].as_str().unwrap().as_bytes().to_vec(),
        tampered: b64("tampered_manifest"),
        other_key: v["signature_other_key"]
            .as_str()
            .unwrap()
            .as_bytes()
            .to_vec(),
        expect: v["expect"].clone(),
    }
}

fn v(s: &str) -> Version {
    s.parse().unwrap()
}

#[test]
fn a_correctly_signed_manifest_parses_with_both_s_forms() {
    let t = vectors();
    for sig in [&t.low_s, &t.high_s] {
        let m = update::verify(&t.manifest, sig, &t.key).expect("驗得過");
        assert_eq!(m.version, v(t.expect["version"].as_str().unwrap()));
        assert_eq!(
            m.min_version,
            Some(v(t.expect["min_version"].as_str().unwrap()))
        );
        let w = m.windows.as_ref().unwrap();
        assert_eq!(w.name.as_str(), t.expect["windows_name"].as_str().unwrap());
        assert_eq!(w.size, t.expect["windows_size"].as_u64().unwrap());
        assert!(m.notes.contains('\n'), "發佈說明的換行保留");
    }
    let mut padded = t.low_s.clone();
    padded.extend_from_slice(b"\r\n");
    assert!(
        update::verify(&t.manifest, &padded, &t.key).is_ok(),
        "簽章檔結尾的換行不算"
    );
}

#[test]
fn tampered_bytes_another_key_or_garbage_are_rejected() {
    let t = vectors();
    let bad = |m: &[u8], s: &[u8], k: &TrustedKey| {
        matches!(update::verify(m, s, k), Err(UpdateError::BadSignature))
    };
    assert!(bad(&t.tampered, &t.low_s, &t.key), "改過版本號");
    let mut one_byte = t.manifest.clone();
    *one_byte.last_mut().unwrap() = b' ';
    assert!(bad(&one_byte, &t.low_s, &t.key), "最後一個位元組不同");
    assert!(bad(&t.manifest, &t.other_key, &t.key), "別把鑰匙簽的");
    assert!(
        bad(&t.manifest, &t.low_s, &TrustedKey::release()),
        "測試金鑰簽的，正式公鑰不收"
    );
    assert!(bad(&t.manifest, b"not base64 !!", &t.key));
    assert!(bad(&t.manifest, b"", &t.key));
}

#[test]
fn the_release_public_key_is_readable() {
    TrustedKey::release();
}

#[test]
fn versions_compare_by_number_not_by_text() {
    assert!(v("0.1.10") > v("0.1.9"));
    assert!(v("0.2.0") > v("0.1.99"));
    assert!(v("1.0.0") > v("0.99.99"));
    assert_eq!(v("1.2.3").to_string(), "1.2.3");
    for bad in [
        "1.2",
        "1.2.3.4",
        "a.b.c",
        "1.2.-3",
        " 1.2.3",
        "1..3",
        "1.2.3 ",
        "99999999999.0.0",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad} 不該讀得出來");
    }
}

#[test]
fn the_program_version_is_the_repo_version_file() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../VERSION");
    let file = std::fs::read_to_string(path).unwrap();
    assert_eq!(Version::current(), v(file.trim()));
}

fn manifest(version: &str, min: Option<&str>, windows: bool) -> Manifest {
    let asset = serde_json::json!({
        "name": "meme-library-setup.exe", "url": "http://127.0.0.1:1/x", "size": 1,
        "sha256": "00".repeat(32),
    });
    serde_json::from_value(serde_json::json!({
        "format": 1, "version": version, "published": "2026-12-07", "notes": "說明",
        "min_version": min, "windows": if windows { asset } else { serde_json::Value::Null },
        "android": null,
    }))
    .unwrap()
}

#[test]
fn newer_versions_are_offered_and_the_rest_are_not() {
    let cur = v("0.1.9");
    assert_eq!(
        update::judge(&manifest("0.1.9", None, true), cur, Platform::Windows),
        Verdict::UpToDate
    );
    assert_eq!(
        update::judge(&manifest("0.1.8", None, true), cur, Platform::Windows),
        Verdict::UpToDate
    );
    match update::judge(&manifest("0.1.10", None, true), cur, Platform::Windows) {
        Verdict::Available(o) => {
            assert_eq!(o.version, v("0.1.10"));
            assert_eq!(o.notes, "說明");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        update::judge(
            &manifest("0.3.0", Some("0.2.0"), true),
            cur,
            Platform::Windows
        ),
        Verdict::ManualOnly {
            version: v("0.3.0")
        }
    );
    assert!(matches!(
        update::judge(
            &manifest("0.3.0", Some("0.1.9"), true),
            cur,
            Platform::Windows
        ),
        Verdict::Available(_)
    ));
    assert_eq!(
        update::judge(&manifest("0.2.0", None, true), cur, Platform::Android),
        Verdict::UpToDate,
        "這個平台沒有檔案就當作沒有更新"
    );
}

#[test]
fn unsafe_file_names_and_uppercase_digests_are_refused() {
    for name in ["../evil.exe", "a\\b.exe", ".hidden", "梗圖庫.exe", ""] {
        let r: Result<Asset, _> = serde_json::from_value(serde_json::json!({
            "name": name, "url": "u", "size": 1, "sha256": "00".repeat(32),
        }));
        assert!(r.is_err(), "{name:?} 不能當檔名");
    }
    let r: Result<Asset, _> = serde_json::from_value(serde_json::json!({
        "name": "ok.exe", "url": "u", "size": 1, "sha256": "AB".repeat(32),
    }));
    assert!(r.is_err(), "sha256 要小寫");
}

const HOUR: i64 = 3600 * 1000;

#[test]
fn automatic_checks_happen_once_per_local_calendar_day() {
    // 2026-12-06 16:00 UTC = 12-07 00:00 台灣時間
    let midnight = Time(1_796_572_800_000);
    assert!(update::due(None, midnight), "從沒查過");
    assert!(
        !update::due(Some(midnight), Time(midnight.0 + 23 * HOUR)),
        "同一天"
    );
    assert!(
        update::due(Some(midnight), Time(midnight.0 + 24 * HOUR)),
        "隔天"
    );
    assert!(
        update::due(Some(Time(midnight.0 - HOUR)), midnight),
        "前一天 23:00 查過，過了午夜就再查（不是滿 24 小時）"
    );
    assert!(
        update::due(Some(Time(midnight.0 + 48 * HOUR)), midnight),
        "時鐘倒退也會查"
    );
}

enum Reply {
    Body(Vec<u8>),
    Redirect(String),
    Status(u16),
}

/// 一次回一個請求的 HTTP/1.1 假伺服器；路徑對不到就 404。回傳 `http://127.0.0.1:<port>`。
fn serve(routes: Vec<(&str, Reply)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: HashMap<String, Reply> = routes
        .into_iter()
        .map(|(p, r)| (p.to_string(), r))
        .collect();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(stream, &routes);
        }
    });
    base
}

fn answer(mut s: TcpStream, routes: &HashMap<String, Reply>) {
    let mut req = Vec::new();
    let mut byte = [0u8; 1];
    while !req.ends_with(b"\r\n\r\n") {
        if s.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        req.push(byte[0]);
    }
    let line = String::from_utf8_lossy(&req);
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let head = |status: &str, extra: &str, len: usize| {
        format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {len}\r\nConnection: close\r\n\r\n")
    };
    let _ = match routes.get(&path) {
        Some(Reply::Body(b)) => s
            .write_all(head("200 OK", "", b.len()).as_bytes())
            .and_then(|()| s.write_all(b)),
        Some(Reply::Redirect(to)) => {
            s.write_all(head("302 Found", &format!("Location: {to}\r\n"), 0).as_bytes())
        }
        Some(Reply::Status(code)) => s.write_all(head(&format!("{code} X"), "", 0).as_bytes()),
        None => s.write_all(head("404 Not Found", "", 0).as_bytes()),
    };
}

fn closed_port() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    drop(l);
    base
}

#[test]
fn fetching_verifies_the_signature_and_reports_network_trouble_separately() {
    let t = vectors();
    let base = serve(vec![
        ("/good/update.json", Reply::Body(t.manifest.clone())),
        ("/good/update.json.sig", Reply::Body(t.low_s.clone())),
        ("/forged/update.json", Reply::Body(t.tampered.clone())),
        ("/forged/update.json.sig", Reply::Body(t.low_s.clone())),
        ("/broken/update.json", Reply::Status(500)),
    ]);
    let src = |p: &str| Source {
        manifest_url: format!("{base}/{p}/update.json"),
    };
    let m = update::fetch(&src("good"), &t.key).expect("拿得到");
    assert_eq!(m.version, v("0.2.0"));
    assert!(matches!(
        update::fetch(&src("forged"), &t.key),
        Err(UpdateError::BadSignature)
    ));
    assert!(
        matches!(
            update::fetch(&src("missing"), &t.key),
            Err(UpdateError::Network(_))
        ),
        "404"
    );
    assert!(
        matches!(
            update::fetch(&src("broken"), &t.key),
            Err(UpdateError::Network(_))
        ),
        "500"
    );
    let down = Source {
        manifest_url: format!("{}/update.json", closed_port()),
    };
    assert!(
        matches!(update::fetch(&down, &t.key), Err(UpdateError::Network(_))),
        "連不上"
    );
}

#[test]
fn the_release_source_can_be_pointed_elsewhere_for_tests() {
    assert_eq!(
        Source {
            manifest_url: "http://x/update.json".into()
        }
        .signature_url(),
        "http://x/update.json.sig"
    );
    assert!(update::MANIFEST_URL.ends_with("/releases/latest/download/update.json"));
}

fn asset(base: &str, path: &str, body: &[u8]) -> Asset {
    use sha2::Digest as _;
    let hex: String = sha2::Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    serde_json::from_value(serde_json::json!({
        "name": "meme-library-setup-0.2.0.exe", "url": format!("{base}{path}"),
        "size": body.len(), "sha256": hex,
    }))
    .unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn a_download_follows_redirects_and_lands_only_when_size_and_digest_match() {
    let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let base = serve(vec![
        (
            "/latest/setup.exe",
            Reply::Redirect("/objects/setup.exe".into()),
        ),
        ("/objects/setup.exe", Reply::Body(body.clone())),
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("梗圖庫更新");
    let a = asset(&base, "/latest/setup.exe", &body);
    let seen = std::cell::Cell::new(0u64);
    let path = update::download(&a, &dir, &|n| seen.set(n)).expect("下載得到");
    assert_eq!(std::fs::read(&path).unwrap(), body);
    assert_eq!(seen.get(), body.len() as u64, "進度報到最後一個位元組");
    assert_eq!(
        files(&dir),
        vec!["meme-library-setup-0.2.0.exe"],
        "沒有留下 .part"
    );
    update::check_file(&path, &a).expect("核對得過");
}

#[test]
fn a_wrong_digest_or_size_leaves_nothing_behind() {
    let body = b"the real installer".to_vec();
    let evil = b"something else!!!!".to_vec();
    assert_eq!(body.len(), evil.len());
    let base = serve(vec![
        ("/evil", Reply::Body(evil)),
        (
            "/long",
            Reply::Body(b"the real installer plus more".to_vec()),
        ),
        ("/short", Reply::Body(b"the real".to_vec())),
    ]);
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert!(matches!(
        update::download(&asset(&base, "/evil", &body), dir, &|_| {}),
        Err(UpdateError::DigestMismatch)
    ));
    assert!(matches!(
        update::download(&asset(&base, "/long", &body), dir, &|_| {}),
        Err(UpdateError::SizeMismatch { .. })
    ));
    assert!(matches!(
        update::download(&asset(&base, "/short", &body), dir, &|_| {}),
        Err(UpdateError::SizeMismatch { .. })
    ));
    assert!(files(dir).is_empty(), "全部刪掉：{:?}", files(dir));
}

#[test]
fn an_already_downloaded_good_file_is_reused_and_a_bad_one_replaced() {
    let body = b"installer bytes".to_vec();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let offline = asset(&closed_port(), "/setup.exe", &body);
    std::fs::write(dir.join(offline.name.as_str()), &body).unwrap();
    let path = update::download(&offline, dir, &|_| {}).expect("已經有了，不用連線");
    assert_eq!(std::fs::read(path).unwrap(), body);

    let base = serve(vec![("/setup.exe", Reply::Body(body.clone()))]);
    let online = asset(&base, "/setup.exe", &body);
    std::fs::write(dir.join(online.name.as_str()), b"stale junk").unwrap();
    let path = update::download(&online, dir, &|_| {}).expect("重抓");
    assert_eq!(std::fs::read(&path).unwrap(), body);
    std::fs::write(&path, b"swapped after download").unwrap();
    assert!(
        update::check_file(&path, &online).is_err(),
        "裝之前再核對一次會抓到被換掉"
    );
}
