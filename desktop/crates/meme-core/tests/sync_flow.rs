use meme_core::model::{
    Change, DeviceId, Lamport, MediaKind, MemeFacts, MemeId, Op, PHash, Seq, Sha256, Source, Time,
};
use meme_core::store::Store;
use meme_core::sync::{
    self, LocalPeer, LogPos, Page, Peer, SyncError, SyncOptions, accept_push, apply_page,
    export_page, have_from,
};

fn lib() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::init(tmp.path()).unwrap();
    (tmp, store)
}

/// 收一張圖：原圖寫進 blobs（`meme add` 是 M1 的事，這裡只做同步要的最小部分）。
fn add_with_blob(store: &mut Store, bytes: &[u8], thumb: Option<&[u8]>) -> MemeId {
    let sha = Sha256::of(bytes);
    let id = MemeId::generate();
    let facts = MemeFacts {
        id,
        sha256: sha,
        phash: PHash(0),
        kind: MediaKind::Png,
        width: 1,
        height: 1,
        bytes: bytes.len() as u64,
        added_at: Time(1),
        source: Source::Clipboard,
        derived_from: None,
    };
    store.record(Op::AddMeme(facts), Time(1)).unwrap();
    let path = store.blob_path(&sha, MediaKind::Png);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    if let Some(t) = thumb {
        std::fs::write(store.thumb_path(&sha), t).unwrap();
    }
    id
}

fn note(store: &mut Store, id: MemeId, text: &str) {
    store
        .record(
            Op::SetNote {
                id,
                note: text.into(),
            },
            Time(2),
        )
        .unwrap();
}

fn sync_once(client: &mut Store, host: &mut Store) -> sync::Report {
    let asker = client.device().clone();
    let mut peer = LocalPeer { host, asker };
    sync::run(client, &mut peer, SyncOptions::default()).unwrap()
}

#[test]
fn one_round_makes_both_libraries_identical_including_blobs_and_thumbs() {
    let (_ta, mut pc) = lib();
    let (_tb, mut phone) = lib();
    let pc_meme = add_with_blob(&mut pc, b"pc png bytes", Some(b"pc thumb"));
    note(&mut pc, pc_meme, "電腦寫的");
    let phone_meme = add_with_blob(&mut phone, b"phone png bytes", None);
    note(&mut phone, phone_meme, "手機寫的");

    let report = sync_once(&mut phone, &mut pc);
    assert_eq!(report.pulled_new, 2);
    assert_eq!(report.pushed, 2);
    assert_eq!(
        (report.blobs_down, report.thumbs_down, report.blobs_up),
        (1, 1, 1)
    );
    assert_eq!(sync::dump(&pc).unwrap(), sync::dump(&phone).unwrap());
    assert!(
        sync::dump(&pc)
            .unwrap()
            .lines()
            .skip(1)
            .all(|l| l.contains("\"blob\":true"))
    );
    let thumb = phone.thumb_path(&Sha256::of(b"pc png bytes"));
    assert_eq!(std::fs::read(thumb).unwrap(), b"pc thumb");

    let again = sync_once(&mut phone, &mut pc);
    assert_eq!(
        (
            again.pulled_new,
            again.pushed,
            again.blobs_down,
            again.blobs_up
        ),
        (0, 0, 0, 0),
        "第二輪沒有新東西要搬：{again:?}"
    );
    assert_eq!(
        again.pulled_duplicate, 2,
        "電腦日誌裡手機推上去的那兩筆回來是重複"
    );
}

#[test]
fn pull_pages_through_more_than_one_page_and_remembers_the_cursor() {
    let (_ta, mut pc) = lib();
    let (_tb, mut phone) = lib();
    let id = add_with_blob(&mut pc, b"x", None);
    for i in 0..(sync::PAGE_MAX + 20) {
        note(&mut pc, id, &format!("第 {i} 版"));
    }
    let report = sync_once(&mut phone, &mut pc);
    assert_eq!(report.pulled_new, sync::PAGE_MAX + 21);
    assert_eq!(
        sync::pulled_pos(&phone, pc.device()).unwrap(),
        sync::head(&pc).unwrap()
    );
    assert_eq!(sync::dump(&pc).unwrap(), sync::dump(&phone).unwrap());
}

#[test]
fn a_page_applied_without_its_cursor_is_only_duplicates_next_time() {
    let (_ta, mut pc) = lib();
    let (_tb, mut phone) = lib();
    let id = add_with_blob(&mut pc, b"x", None);
    note(&mut pc, id, "a");
    let page = export_page(&pc, LogPos(0), 10).unwrap();
    for c in &page.changes {
        phone.apply(c).unwrap();
    }
    assert_eq!(sync::pulled_pos(&phone, pc.device()).unwrap(), LogPos(0));
    let report = sync_once(&mut phone, &mut pc);
    assert_eq!((report.pulled_new, report.pulled_duplicate), (0, 2));
    assert_eq!(sync::dump(&pc).unwrap(), sync::dump(&phone).unwrap());
}

#[test]
fn a_cursor_beyond_the_hosts_log_starts_over_from_zero() {
    let (_ta, mut pc) = lib();
    let (_tb, mut phone) = lib();
    let id = add_with_blob(&mut pc, b"x", None);
    note(&mut pc, id, "a");
    let pc_dev = pc.device().clone();
    let bogus = Page {
        changes: vec![],
        next: LogPos(9_999),
        head: LogPos(9_999),
        more: false,
    };
    apply_page(&mut phone, &pc_dev, &bogus).unwrap();
    let report = sync_once(&mut phone, &mut pc);
    assert_eq!(
        report.pulled_new, 2,
        "電腦換過庫或還原過，游標比它的日誌長，要重拉"
    );
    assert_eq!(sync::dump(&pc).unwrap(), sync::dump(&phone).unwrap());
}

fn forged(device: &str, seq: u64, lamport: u64) -> Change {
    Change {
        seq: Seq(seq),
        device: device.parse().unwrap(),
        lamport: Lamport(lamport),
        at: Time(0),
        op: Op::Delete {
            id: MemeId::from_parts(1, 1),
        },
    }
}

#[test]
fn a_paired_device_cannot_push_changes_in_another_devices_name() {
    let (_ta, mut pc) = lib();
    let phone: DeviceId = "phone-1".parse().unwrap();
    let pc_dev = pc.device().to_string();
    let err = accept_push(&mut pc, &phone, &[forged(&pc_dev, 99, 1)]).unwrap_err();
    assert!(matches!(err, SyncError::Forbidden(_)), "{err:?}");
    let err = accept_push(&mut pc, &phone, &[forged("phone-2", 1, 1)]).unwrap_err();
    assert!(matches!(err, SyncError::Forbidden(_)), "{err:?}");
    assert_eq!(sync::head(&pc).unwrap(), LogPos(0), "整批都不收");
}

#[test]
fn counters_outside_the_safe_range_and_oversized_batches_are_refused() {
    let (_ta, mut pc) = lib();
    let phone: DeviceId = "phone-1".parse().unwrap();
    for bad in [
        forged("phone-1", 0, 1),
        forged("phone-1", 1, sync::MAX_COUNTER + 1),
        forged("phone-1", sync::MAX_COUNTER + 1, 1),
    ] {
        let err = accept_push(&mut pc, &phone, &[bad]).unwrap_err();
        assert!(matches!(err, SyncError::BadRequest(_)), "{err:?}");
    }
    let many: Vec<Change> = (1..=sync::PAGE_MAX as u64 + 1)
        .map(|s| forged("phone-1", s, s))
        .collect();
    assert!(matches!(
        accept_push(&mut pc, &phone, &many),
        Err(SyncError::TooMany { .. })
    ));
    let ok = accept_push(&mut pc, &phone, &[forged("phone-1", 1, sync::MAX_COUNTER)]).unwrap();
    assert_eq!(ok, vec![sync::ApplyResult::New]);
    let next = pc
        .record(
            Op::Delete {
                id: MemeId::from_parts(1, 1),
            },
            Time(1),
        )
        .unwrap();
    assert_eq!(
        next.lamport,
        Lamport(sync::MAX_COUNTER + 1),
        "上限內的 lamport 再加一還在 sqlite 範圍內"
    );
}

#[test]
fn have_from_stops_at_the_first_gap() {
    let (_ta, mut pc) = lib();
    let phone: DeviceId = "phone-1".parse().unwrap();
    assert_eq!(have_from(&pc, &phone).unwrap(), Seq(0));
    accept_push(
        &mut pc,
        &phone,
        &[forged("phone-1", 2, 2), forged("phone-1", 3, 3)],
    )
    .unwrap();
    assert_eq!(have_from(&pc, &phone).unwrap(), Seq(0), "沒有第 1 筆就是 0");
    accept_push(
        &mut pc,
        &phone,
        &[forged("phone-1", 1, 1), forged("phone-1", 5, 5)],
    )
    .unwrap();
    assert_eq!(have_from(&pc, &phone).unwrap(), Seq(3), "1..=3 在、4 不在");
}

#[test]
fn a_blob_whose_bytes_do_not_match_its_sha_is_not_written() {
    let (_ta, mut pc) = lib();
    let id = add_with_blob(&mut pc, b"real", None);
    let sha = pc.meme(id).unwrap().unwrap().facts.sha256;
    std::fs::remove_file(pc.blob_path(&sha, MediaKind::Png)).unwrap();
    let err = sync::write_blob(&pc, &sha, b"fake").unwrap_err();
    assert!(matches!(err, SyncError::HashMismatch { .. }), "{err:?}");
    assert!(!pc.blob_path(&sha, MediaKind::Png).exists());
    assert!(sync::write_blob(&pc, &sha, b"real").unwrap());
    assert!(
        !sync::write_blob(&pc, &sha, b"real").unwrap(),
        "已經有了就不再寫"
    );
    let unknown = Sha256::of(b"nobody has this");
    assert!(matches!(
        sync::write_blob(&pc, &unknown, b"nobody has this"),
        Err(SyncError::NotFound)
    ));
}

#[test]
fn the_host_only_asks_a_device_for_blobs_that_device_added() {
    let (_ta, mut pc) = lib();
    let (_tb, mut phone) = lib();
    add_with_blob(&mut phone, b"phone 1", None);
    add_with_blob(&mut pc, b"pc 1", None);
    let pc_sha = Sha256::of(b"pc 1");
    std::fs::remove_file(pc.blob_path(&pc_sha, MediaKind::Png)).unwrap();
    let asker = phone.device().clone();
    let page = export_page(&phone, LogPos(0), 100).unwrap();
    accept_push(&mut pc, &asker, &page.changes).unwrap();
    let mut peer = LocalPeer {
        host: &mut pc,
        asker,
    };
    assert_eq!(peer.missing_blobs().unwrap(), vec![Sha256::of(b"phone 1")]);
}

#[test]
fn syncing_with_a_copy_of_the_same_library_is_refused() {
    let (_ta, mut pc) = lib();
    let copy_dir = tempfile::tempdir().unwrap();
    for name in ["library.sqlite", "library.sqlite-wal"] {
        let src = pc.dir().join(name);
        if src.exists() {
            std::fs::copy(src, copy_dir.path().join(name)).unwrap();
        }
    }
    let mut copy = Store::open(copy_dir.path()).unwrap();
    assert_eq!(copy.device(), pc.device());
    let asker = copy.device().clone();
    let mut peer = LocalPeer {
        host: &mut pc,
        asker,
    };
    assert!(matches!(
        sync::run(&mut copy, &mut peer, SyncOptions::default()),
        Err(SyncError::Protocol(_))
    ));
}

#[test]
fn paging_with_any_page_size_returns_the_host_log_once_in_arrival_order() {
    let (_ta, mut pc) = lib();
    let phone: DeviceId = "phone-1".parse().unwrap();
    let id = MemeId::from_parts(1, 1);
    let mut arrival = Vec::new();
    let mut phone_seq = 0;
    for round in 0..6u64 {
        for _ in 0..3 {
            let c = pc.record(Op::Delete { id }, Time(0)).unwrap();
            arrival.push((c.device.to_string(), c.seq.0));
        }
        let batch: Vec<Change> = (0..round)
            .map(|_| {
                phone_seq += 1;
                forged("phone-1", phone_seq, 100 + phone_seq)
            })
            .collect();
        accept_push(&mut pc, &phone, &batch).unwrap();
        arrival.extend(batch.iter().map(|c| (c.device.to_string(), c.seq.0)));
    }
    for size in 1..=7 {
        let mut got = Vec::new();
        let mut since = LogPos(0);
        loop {
            let page = export_page(&pc, since, size).unwrap();
            assert!(page.changes.len() <= size);
            got.extend(page.changes.iter().map(|c| (c.device.to_string(), c.seq.0)));
            since = page.next;
            if !page.more {
                break;
            }
        }
        assert_eq!(got, arrival, "頁大小 {size}");
    }
}
