//! 雲端信箱對假 S3 的端到端：電腦推、手機拉、手機放信箱、電腦收，以及每一步重跑與中途斷線。
//! 圖是合成的位元組，不是任何人的真梗圖。

mod fake_s3;

use std::cell::Cell;
use std::time::Duration;

use fake_s3::FakeS3;
use meme_core::cloud::mailbox::{self, CloudCursor, MailKey, PullOptions, SEGMENT_MAX, SHARE_TTL};
use meme_core::cloud::s3::S3Remote;
use meme_core::cloud::{CloudError, ObjectInfo, ObjectKey, Remote, Result};
use meme_core::model::{MediaKind, MemeFacts, MemeId, Op, PHash, Sha256, Source, TagId, Time};
use meme_core::store::Store;
use meme_core::sync::LogPos;
use tempfile::TempDir;

fn new_library() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::init(dir.path()).unwrap();
    (dir, store)
}

struct Added {
    facts: MemeFacts,
    bytes: Vec<u8>,
}

/// 合成一張「圖」：內容是固定的假位元組，檔案落在庫的 blobs\，要的話連縮圖。
fn add_meme(store: &mut Store, n: u32, kind: MediaKind, thumb: bool, source: Source) -> Added {
    let bytes = format!("synthetic image #{n} / {kind:?} / ")
        .repeat(40 + n as usize)
        .into_bytes();
    let sha256 = Sha256::of(&bytes);
    let facts = MemeFacts {
        id: MemeId::generate(),
        sha256,
        phash: PHash(u64::from(n)),
        kind,
        width: 320,
        height: 240,
        bytes: bytes.len() as u64,
        added_at: Time(1_765_000_000_000 + i64::from(n)),
        source,
        derived_from: None,
    };
    let path = store.blob_path(&sha256, kind);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    if thumb {
        std::fs::write(store.thumb_path(&sha256), format!("thumb of {n}")).unwrap();
    }
    store
        .record(
            Op::AddMeme(facts.clone()),
            Time(1_765_000_000_000 + i64::from(n)),
        )
        .unwrap();
    Added { facts, bytes }
}

fn drop_source(n: u32) -> Source {
    Source::Drop {
        original_name: format!("meme-{n}.png"),
    }
}

/// 電腦庫：5 張圖加上各種後續改動。回傳所有圖的 id。
fn populate_pc(pc: &mut Store) -> Vec<Added> {
    let added: Vec<Added> = (1..=5)
        .map(|n| {
            let kind = if n % 2 == 0 {
                MediaKind::Gif
            } else {
                MediaKind::Png
            };
            add_meme(pc, n, kind, n != 2 && n != 4, drop_source(n))
        })
        .collect();
    let id = |i: usize| added[i].facts.id;
    let at = Time(1_765_000_100_000);
    pc.record(
        Op::SetNote {
            id: id(0),
            note: "下班".into(),
        },
        at,
    )
    .unwrap();
    pc.record(
        Op::TagAdd {
            id: id(0),
            tag: "加班".parse::<TagId>().unwrap(),
        },
        at,
    )
    .unwrap();
    pc.record(
        Op::TagAdd {
            id: id(1),
            tag: "貓".parse::<TagId>().unwrap(),
        },
        at,
    )
    .unwrap();
    pc.record(
        Op::SetFavorite {
            id: id(2),
            on: true,
        },
        at,
    )
    .unwrap();
    pc.record(Op::Used { id: id(2), at }, at).unwrap();
    pc.record(Op::Delete { id: id(4) }, at).unwrap();
    added
}

fn assert_same_view(a: &Store, b: &Store, ids: &[MemeId]) {
    for id in ids {
        assert_eq!(
            a.meme(*id).unwrap(),
            b.meme(*id).unwrap(),
            "圖 {id} 兩邊不一樣"
        );
        assert!(a.meme(*id).unwrap().is_some(), "圖 {id} 應該存在");
    }
}

fn remote_for(fake: &FakeS3) -> S3Remote {
    S3Remote::new(&fake.config()).unwrap()
}

fn total_puts(fake: &FakeS3) -> usize {
    fake.count("PUT", "")
}

#[test]
fn pc_pushes_phone_pulls_phone_posts_pc_collects_and_every_rerun_is_free() {
    let fake = FakeS3::start(3);
    let remote = remote_for(&fake);
    let (_pc_dir, mut pc) = new_library();
    let added = populate_pc(&mut pc);
    let ids: Vec<MemeId> = added.iter().map(|a| a.facts.id).collect();

    let pushed = mailbox::push(&remote, &pc).unwrap();
    println!("電腦推：{pushed:?}");
    assert_eq!(pushed.blobs_uploaded, 5);
    assert_eq!(pushed.thumbs_uploaded, 3, "只有三張有縮圖");
    assert_eq!((pushed.segments, pushed.changes), (1, 11));
    let segment = MailKey::Segment {
        device: pc.device().clone(),
        from: LogPos(1),
        to: LogPos(11),
    }
    .object_key();
    assert!(
        fake.keys().contains(&segment.to_string()),
        "{:?}",
        fake.keys()
    );
    assert_eq!(
        fake.content_type(&format!("blobs/{}", added[1].facts.sha256))
            .as_deref(),
        Some("image/gif")
    );
    assert_eq!(
        fake.body(&format!("blobs/{}", added[0].facts.sha256))
            .unwrap(),
        added[0].bytes
    );

    let (_phone_dir, mut phone) = new_library();
    let mut phone_cursor = CloudCursor::default();
    let pulled = mailbox::pull(
        &remote,
        &mut phone,
        &mut phone_cursor,
        PullOptions::default(),
    )
    .unwrap();
    println!("手機拉：{pulled:?}");
    assert_eq!((pulled.applied, pulled.duplicates), (11, 0));
    assert_eq!(pulled.thumbs_fetched, 3);
    assert_eq!(pulled.missing_thumbs.len(), 2);
    assert!(
        !phone
            .blob_path(&added[0].facts.sha256, MediaKind::Png)
            .exists(),
        "原圖用到才拉"
    );
    assert_same_view(&pc, &phone, &ids);

    let fetched = mailbox::fetch_blob(&remote, &phone, &added[0].facts).unwrap();
    assert_eq!(fetched, Some(true));
    assert_eq!(
        std::fs::read(phone.blob_path(&added[0].facts.sha256, MediaKind::Png)).unwrap(),
        added[0].bytes
    );
    assert_eq!(
        mailbox::fetch_blob(&remote, &phone, &added[0].facts).unwrap(),
        Some(false)
    );

    let shared = add_meme(
        &mut phone,
        90,
        MediaKind::Png,
        false,
        Source::ShareSheet {
            from_app: "LINE".into(),
        },
    );
    let at = Time(1_765_000_200_000);
    phone
        .record(
            Op::SetNote {
                id: added[2].facts.id,
                note: "手機寫的".into(),
            },
            at,
        )
        .unwrap();
    phone
        .record(
            Op::TagAdd {
                id: shared.facts.id,
                tag: "新".parse().unwrap(),
            },
            at,
        )
        .unwrap();
    let posted = mailbox::post_inbox(&remote, &phone, &mut phone_cursor).unwrap();
    println!("手機放信箱：{posted:?}");
    assert_eq!((posted.changes, posted.blobs_uploaded), (3, 1));
    let inbox: Vec<String> = fake
        .keys()
        .into_iter()
        .filter(|k| k.starts_with("inbox/"))
        .collect();
    assert_eq!(inbox.len(), 4, "{inbox:?}");

    let collected = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    println!("電腦收信箱：{collected:?}");
    assert_eq!(
        (
            collected.applied,
            collected.duplicates,
            collected.blobs_fetched
        ),
        (3, 0, 1)
    );
    assert_eq!(collected.remaining, 0);
    assert!(collected.rejected.is_empty() && collected.deferred == 0);
    assert_eq!(collected.missing_thumbs, vec![shared.facts.sha256]);
    assert!(
        fake.keys().iter().all(|k| !k.starts_with("inbox/")),
        "信箱要清空：{:?}",
        fake.keys()
    );
    assert_eq!(
        std::fs::read(pc.blob_path(&shared.facts.sha256, MediaKind::Png)).unwrap(),
        shared.bytes
    );
    assert_eq!(
        pc.meme(added[2].facts.id).unwrap().unwrap().note,
        "手機寫的"
    );

    let mut all_ids = ids.clone();
    all_ids.push(shared.facts.id);
    let repushed = mailbox::push(&remote, &pc).unwrap();
    println!("電腦再推：{repushed:?}");
    assert_eq!(
        (repushed.segments, repushed.changes, repushed.blobs_uploaded),
        (1, 3, 1)
    );
    let repulled = mailbox::pull(
        &remote,
        &mut phone,
        &mut phone_cursor,
        PullOptions::default(),
    )
    .unwrap();
    println!("手機再拉：{repulled:?}");
    assert_eq!(repulled.applied, 0, "手機自己的三筆從電腦的分段回來是重複");
    assert_eq!(repulled.duplicates, 3);
    assert_same_view(&pc, &phone, &all_ids);

    let puts_before = total_puts(&fake);
    let deletes_before = fake.count("DELETE", "");
    let r1 = mailbox::push(&remote, &pc).unwrap();
    let r2 = mailbox::pull(
        &remote,
        &mut phone,
        &mut phone_cursor,
        PullOptions { fetch_blobs: false },
    )
    .unwrap();
    let r3 = mailbox::post_inbox(&remote, &phone, &mut phone_cursor).unwrap();
    let r4 = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    assert_eq!(
        (r1.segments, r1.blobs_uploaded, r1.thumbs_uploaded),
        (0, 0, 0)
    );
    assert_eq!(r2.applied + r2.duplicates, 0);
    assert_eq!(r3.changes, 0);
    assert_eq!(r4.applied + r4.duplicates, 0);
    println!(
        "整套重跑：PUT 次數 {puts_before} -> {}，DELETE 次數 {deletes_before} -> {}",
        total_puts(&fake),
        fake.count("DELETE", "")
    );
    assert_eq!(total_puts(&fake), puts_before, "重跑不能再傳任何東西");
    assert_eq!(fake.count("DELETE", ""), deletes_before);

    let mut cold = CloudCursor::default();
    let (_cold_dir, mut fresh) = new_library();
    mailbox::pull(
        &remote,
        &mut fresh,
        &mut cold,
        PullOptions { fetch_blobs: true },
    )
    .unwrap();
    assert_same_view(&pc, &fresh, &all_ids);
    assert_eq!(
        std::fs::read(fresh.blob_path(&added[3].facts.sha256, MediaKind::Gif)).unwrap(),
        added[3].bytes
    );
    assert_eq!(
        cold.pulled, phone_cursor.pulled,
        "游標弄丟從頭拉，結果與游標一樣"
    );

    assert!(
        fake.rejected().is_empty(),
        "假 S3 驗簽沒有拒絕任何請求：{:?}",
        fake.rejected()
    );
}

#[test]
fn more_than_one_segment_and_the_next_push_continues_where_the_cloud_left_off() {
    let fake = FakeS3::start(1000);
    let remote = remote_for(&fake);
    let (_dir, mut pc) = new_library();
    let a = add_meme(&mut pc, 1, MediaKind::Png, true, drop_source(1));
    for i in 0..(SEGMENT_MAX as u32 * 2 + 3) {
        pc.record(
            Op::SetNote {
                id: a.facts.id,
                note: format!("v{i}"),
            },
            Time(1_765_000_000_000 + i64::from(i)),
        )
        .unwrap();
    }
    let total = SEGMENT_MAX * 2 + 4;
    let first = mailbox::push(&remote, &pc).unwrap();
    assert_eq!((first.segments, first.changes), (3, total));
    let segments: Vec<String> = fake
        .keys()
        .into_iter()
        .filter(|k| k.starts_with("changes/"))
        .collect();
    assert_eq!(segments.len(), 3);
    assert!(
        segments[0].ends_with("/000000000001-000000000500.json"),
        "{segments:?}"
    );
    assert!(
        segments[2].ends_with(&format!("/000000001001-{:012}.json", total)),
        "{segments:?}"
    );

    pc.record(
        Op::SetFavorite {
            id: a.facts.id,
            on: true,
        },
        Time(1_765_000_999_000),
    )
    .unwrap();
    let second = mailbox::push(&remote, &pc).unwrap();
    assert_eq!((second.segments, second.changes), (1, 1));
    assert!(fake.keys().iter().any(|k| k.ends_with(&format!(
        "/{:012}-{:012}.json",
        total + 1,
        total + 1
    ))));

    let (_pd, mut phone) = new_library();
    let mut cursor = CloudCursor::default();
    let report = mailbox::pull(&remote, &mut phone, &mut cursor, PullOptions::default()).unwrap();
    assert_eq!(report.applied, total + 1);
    assert_eq!(
        phone.meme(a.facts.id).unwrap().unwrap().note,
        format!("v{}", SEGMENT_MAX * 2 + 2)
    );
    assert!(phone.meme(a.facts.id).unwrap().unwrap().favorite);
}

#[test]
fn a_missing_segment_is_reported_not_skipped() {
    let fake = FakeS3::start(1000);
    let remote = remote_for(&fake);
    let (_dir, mut pc) = new_library();
    let a = add_meme(&mut pc, 1, MediaKind::Png, false, drop_source(1));
    mailbox::push(&remote, &pc).unwrap();
    pc.record(
        Op::SetNote {
            id: a.facts.id,
            note: "二".into(),
        },
        Time(1_765_000_000_001),
    )
    .unwrap();
    mailbox::push(&remote, &pc).unwrap();
    let first = MailKey::Segment {
        device: pc.device().clone(),
        from: LogPos(1),
        to: LogPos(1),
    };
    remote.delete(&first.object_key()).unwrap();

    let (_pd, mut phone) = new_library();
    let err = mailbox::pull(
        &remote,
        &mut phone,
        &mut CloudCursor::default(),
        PullOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            CloudError::SegmentGap {
                have: 0,
                next_from: 2,
                ..
            }
        ),
        "{err}"
    );
}

#[test]
fn collect_waits_for_a_late_blob_and_refuses_a_blob_that_does_not_match_its_name() {
    let fake = FakeS3::start(1000);
    let remote = remote_for(&fake);
    let (_pd, mut phone) = new_library();
    let (_dir, mut pc) = new_library();
    let shared = add_meme(
        &mut phone,
        7,
        MediaKind::Png,
        false,
        Source::ShareSheet {
            from_app: "x".into(),
        },
    );
    let mut cursor = CloudCursor::default();
    mailbox::post_inbox(&remote, &phone, &mut cursor).unwrap();
    let blob_key = MailKey::InboxBlob {
        device: phone.device().clone(),
        sha256: shared.facts.sha256,
    }
    .object_key();

    let original = remote.get(&blob_key).unwrap().unwrap();
    remote.delete(&blob_key).unwrap();
    let first = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    assert_eq!(
        (first.applied, first.deferred, first.remaining),
        (0, 1, 1),
        "原圖沒到就先留著"
    );
    assert!(pc.meme(shared.facts.id).unwrap().is_none());

    remote
        .put(&blob_key, b"not the image", "image/png")
        .unwrap();
    let second = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    assert_eq!(second.applied, 0);
    assert_eq!(second.rejected.len(), 1, "{second:?}");
    assert!(pc.meme(shared.facts.id).unwrap().is_none());
    assert!(!pc.blob_path(&shared.facts.sha256, MediaKind::Png).exists());

    remote.put(&blob_key, &original, "image/png").unwrap();
    let third = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    assert_eq!((third.applied, third.remaining), (1, 0));
    assert!(pc.meme(shared.facts.id).unwrap().is_some());
}

#[test]
fn a_change_whose_file_name_disagrees_with_its_content_is_left_alone() {
    let fake = FakeS3::start(1000);
    let remote = remote_for(&fake);
    let (_pd, mut phone) = new_library();
    let (_dir, mut pc) = new_library();
    let shared = add_meme(&mut phone, 8, MediaKind::Png, false, drop_source(8));
    let change = phone
        .record(
            Op::SetNote {
                id: shared.facts.id,
                note: "x".into(),
            },
            Time(1_765_000_000_100),
        )
        .unwrap();
    let forged = MailKey::InboxChange {
        device: phone.device().clone(),
        lamport: meme_core::model::Lamport(change.lamport.0 + 5),
        seq: change.seq,
    };
    remote
        .put(
            &forged.object_key(),
            &serde_json::to_vec(&change).unwrap(),
            "application/json",
        )
        .unwrap();
    let report = mailbox::collect_inbox(&remote, &mut pc).unwrap();
    assert_eq!(
        (report.applied, report.rejected.len(), report.remaining),
        (0, 1, 1)
    );
}

/// 第 `budget` 次呼叫之後全部斷線：驗證「不管在哪一步當掉，重跑都收斂到同一個終態」。
struct Flaky<'a> {
    inner: &'a S3Remote,
    budget: Cell<usize>,
}

impl Flaky<'_> {
    fn tick(&self) -> Result<()> {
        match self.budget.get() {
            0 => Err(CloudError::Transport("測試用斷線".into())),
            n => {
                self.budget.set(n - 1);
                Ok(())
            }
        }
    }
}

impl Remote for Flaky<'_> {
    fn put(&self, k: &ObjectKey, b: &[u8], ct: &str) -> Result<()> {
        self.tick()?;
        self.inner.put(k, b, ct)
    }
    fn get(&self, k: &ObjectKey) -> Result<Option<Vec<u8>>> {
        self.tick()?;
        self.inner.get(k)
    }
    fn head(&self, k: &ObjectKey) -> Result<Option<u64>> {
        self.tick()?;
        self.inner.head(k)
    }
    fn list(&self, p: &str) -> Result<Vec<ObjectInfo>> {
        self.tick()?;
        self.inner.list(p)
    }
    fn delete(&self, k: &ObjectKey) -> Result<()> {
        self.tick()?;
        self.inner.delete(k)
    }
    fn presign_get(&self, k: &ObjectKey, ttl: Duration) -> Result<String> {
        self.inner.presign_get(k, ttl)
    }
}

fn snapshot(fake: &FakeS3) -> Vec<(String, Vec<u8>)> {
    fake.keys()
        .into_iter()
        .map(|k| (k.clone(), fake.body(&k).unwrap()))
        .collect()
}

#[test]
fn push_converges_no_matter_where_the_connection_dies() {
    let (_dir, mut pc) = new_library();
    populate_pc(&mut pc);
    let baseline = {
        let fake = FakeS3::start(2);
        mailbox::push(&remote_for(&fake), &pc).unwrap();
        snapshot(&fake)
    };
    let mut interrupted_at = 0;
    for budget in 0..30 {
        let fake = FakeS3::start(2);
        let real = remote_for(&fake);
        let flaky = Flaky {
            inner: &real,
            budget: Cell::new(budget),
        };
        if mailbox::push(&flaky, &pc).is_err() {
            interrupted_at += 1;
        }
        let blobs_before = fake.count("PUT", "blobs/");
        mailbox::push(&real, &pc).unwrap();
        assert_eq!(
            snapshot(&fake),
            baseline,
            "第 {budget} 次呼叫斷線後重跑的結果不同"
        );
        assert_eq!(
            fake.count("PUT", "blobs/"),
            5,
            "斷線前後加起來每個 blob 只傳一次（斷線前傳了 {blobs_before}）"
        );
    }
    println!("電腦推：在 30 個斷點當中，{interrupted_at} 個真的被打斷，重跑後終態全部一致");
    assert!(interrupted_at >= 10);
}

#[test]
fn collect_converges_no_matter_where_the_connection_dies() {
    let (_pd, mut phone) = new_library();
    let a = add_meme(
        &mut phone,
        21,
        MediaKind::Png,
        false,
        Source::ShareSheet {
            from_app: "x".into(),
        },
    );
    let b = add_meme(
        &mut phone,
        22,
        MediaKind::Gif,
        false,
        Source::ShareSheet {
            from_app: "x".into(),
        },
    );
    phone
        .record(
            Op::TagAdd {
                id: a.facts.id,
                tag: "t".parse().unwrap(),
            },
            Time(1_765_000_300_000),
        )
        .unwrap();

    let mut interrupted_at = 0;
    for budget in 0..40 {
        let fake = FakeS3::start(2);
        let real = remote_for(&fake);
        mailbox::post_inbox(&real, &phone, &mut CloudCursor::default()).unwrap();
        let (_dir, mut pc) = new_library();
        let flaky = Flaky {
            inner: &real,
            budget: Cell::new(budget),
        };
        if mailbox::collect_inbox(&flaky, &mut pc).is_err() {
            interrupted_at += 1;
        }
        let done = mailbox::collect_inbox(&real, &mut pc).unwrap();
        assert_eq!(done.remaining, 0, "第 {budget} 次呼叫斷線後：{done:?}");
        assert!(
            fake.keys().iter().all(|k| !k.starts_with("inbox/")),
            "{:?}",
            fake.keys()
        );
        for added in [&a, &b] {
            assert!(pc.meme(added.facts.id).unwrap().is_some());
            assert_eq!(
                std::fs::read(pc.blob_path(&added.facts.sha256, added.facts.kind)).unwrap(),
                added.bytes
            );
        }
        assert_eq!(pc.meme(a.facts.id).unwrap().unwrap().tags.len(), 1);
    }
    println!(
        "電腦收：在 40 個斷點當中，{interrupted_at} 個真的被打斷，重跑後信箱清空、圖與標籤都在"
    );
    assert!(interrupted_at >= 10);
}

fn plain_get(url: &str) -> (u16, Vec<u8>, Option<String>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let resp = agent.get(url).call().unwrap();
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let body = resp.into_body().read_to_vec().unwrap();
    (status, body, content_type)
}

#[test]
fn share_link_works_inside_its_lifetime_and_is_403_after_it_and_when_tampered() {
    let fake = FakeS3::start(1000);
    let remote = remote_for(&fake);
    let (_dir, mut pc) = new_library();
    let a = add_meme(&mut pc, 5, MediaKind::Png, false, drop_source(5));
    let b = add_meme(&mut pc, 6, MediaKind::Png, false, drop_source(6));
    assert!(
        matches!(
            mailbox::share_url(&remote, &a.facts.sha256, SHARE_TTL),
            Err(CloudError::NotInCloud(_))
        ),
        "還沒推上去的圖沒有分享連結"
    );
    mailbox::push(&remote, &pc).unwrap();

    let url = mailbox::share_url(&remote, &a.facts.sha256, SHARE_TTL).unwrap();
    println!("分享連結（7 天）：{}", url.split('?').next().unwrap());
    assert!(url.contains("X-Amz-Expires=604800"));
    let (status, body, ct) = plain_get(&url);
    assert_eq!(
        (status, body, ct.as_deref()),
        (200, a.bytes.clone(), Some("image/png"))
    );

    let other = mailbox::share_url(&remote, &b.facts.sha256, SHARE_TTL).unwrap();
    let swapped = format!(
        "{}?{}",
        url.split('?').next().unwrap(),
        other.split_once('?').unwrap().1
    );
    assert_eq!(plain_get(&swapped).0, 403, "別張圖的簽章不能借來用");
    let tampered = url.replacen("X-Amz-Signature=", "X-Amz-Signature=0", 1);
    assert_eq!(plain_get(&tampered).0, 403);

    let short = remote
        .presign_get(
            &ObjectKey::new(format!("blobs/{}", a.facts.sha256)).unwrap(),
            Duration::from_secs(60),
        )
        .unwrap();
    assert_eq!(plain_get(&short).0, 200);
    fake.skew_clock(61_000);
    assert_eq!(plain_get(&short).0, 403, "60 秒的連結過 61 秒就失效");
    assert_eq!(plain_get(&url).0, 200, "7 天的連結此時還有效");
    fake.skew_clock(604_800_000 + 1_000);
    let (status, body, _) = plain_get(&url);
    assert_eq!(status, 403);
    assert!(
        String::from_utf8_lossy(&body).contains("expired"),
        "{}",
        String::from_utf8_lossy(&body)
    );
}

#[test]
fn the_fake_server_really_checks_signatures() {
    let fake = FakeS3::start(1000);
    let mut cfg = fake.config();
    cfg.secret = meme_core::cloud::Secret::new("a-different-secret");
    let wrong = S3Remote::new(&cfg).unwrap();
    let key = ObjectKey::new("blobs/x").unwrap();
    let err = wrong.put(&key, b"hi", "text/plain").unwrap_err();
    assert!(
        matches!(&err, CloudError::Http { status: 403, code, .. } if code == "SignatureDoesNotMatch"),
        "{err}"
    );
    assert!(fake.keys().is_empty());

    let right = remote_for(&fake);
    right.put(&key, b"hi", "text/plain").unwrap();
    assert_eq!(right.get(&key).unwrap().as_deref(), Some(&b"hi"[..]));
    assert_eq!(right.head(&key).unwrap(), Some(2));
    assert_eq!(
        right.head(&ObjectKey::new("blobs/nope").unwrap()).unwrap(),
        None
    );
    assert_eq!(
        right.get(&ObjectKey::new("blobs/nope").unwrap()).unwrap(),
        None
    );
    right.delete(&key).unwrap();
    right.delete(&key).unwrap();
    assert!(fake.keys().is_empty());

    let mut other_bucket = fake.config();
    other_bucket.bucket = "someone-elses".into();
    let err = S3Remote::new(&other_bucket).unwrap().get(&key).unwrap_err();
    assert!(matches!(err, CloudError::Http { status: 404, .. }), "{err}");
}

#[test]
fn list_follows_continuation_tokens_and_handles_awkward_keys() {
    let fake = FakeS3::start(3);
    let remote = remote_for(&fake);
    let mut want = Vec::new();
    for i in 0..10 {
        let k = format!("p/k {i:02}&x");
        remote
            .put(&ObjectKey::new(k.clone()).unwrap(), b"1", "x/y")
            .unwrap();
        want.push(k);
    }
    remote
        .put(&ObjectKey::new("q/other").unwrap(), b"1", "x/y")
        .unwrap();
    let got: Vec<String> = remote
        .list("p/")
        .unwrap()
        .into_iter()
        .map(|o| o.key.to_string())
        .collect();
    assert_eq!(got, want);
    assert_eq!(
        fake.events()
            .iter()
            .filter(|e| e.method == "GET" && e.key.is_empty())
            .count(),
        4,
        "10 筆、每頁 3 筆 = 4 頁"
    );
}
