use std::path::PathBuf;

use meme_core::model::{Change, Library, Meme, MemeId};
use meme_core::store::Store;
use meme_core::sync::{
    self, ApplyResult, ErrorBody, MissingBlobs, Page, PairRequest, PairResponse, PushRequest,
    PushResponse, Status,
};
use meme_core::token::PairSecret;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Vector {
    name: String,
    changes: Vec<Change>,
    expect: Expect,
}

#[derive(Deserialize)]
struct Expect {
    results: Vec<ApplyResult>,
    memes: Vec<Value>,
    pending: Vec<MemeId>,
}

fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/vectors")
}

fn summary(m: &Meme) -> Value {
    json!({
        "id": m.facts.id,
        "sha256": m.facts.sha256,
        "note": m.note,
        "tags": m.tags,
        "favorite": m.favorite,
        "use_count": m.use_count,
        "last_used_at": m.last_used_at,
        "deleted_at": m.deleted_at,
    })
}

fn load_vectors() -> Vec<Vector> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(vectors_dir())
        .expect("讀得到 docs/vectors")
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            // pairing-*.json 是雲端信箱的配對碼向量（docs/雲端信箱.md），形狀不同。
            name != "wire.json" && !name.starts_with("pairing-")
        })
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).unwrap();
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} 解析失敗：{e}", p.display()))
        })
        .collect()
}

#[test]
fn every_sync_vector_applies_to_the_expected_state_in_memory_and_in_sqlite() {
    let vectors = load_vectors();
    assert_eq!(
        vectors.len(),
        10,
        "向量數變了就更新這裡（docs/協定.md 的清單也要改）"
    );
    for v in &vectors {
        let mut lib = Library::default();
        let lib_results: Vec<ApplyResult> = v.changes.iter().map(|c| lib.apply(c).into()).collect();
        assert_eq!(
            lib_results, v.expect.results,
            "{}：記憶體庫每筆的結果",
            v.name
        );
        let mut lib_memes: Vec<Meme> = lib.visible().into_iter().chain(lib.trash()).collect();
        lib_memes.sort_by_key(|m| m.id());
        let lib_summaries: Vec<Value> = lib_memes.iter().map(summary).collect();
        assert_eq!(lib_summaries, v.expect.memes, "{}：記憶體庫的狀態", v.name);

        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::init(tmp.path()).unwrap();
        let store_results: Vec<ApplyResult> = v
            .changes
            .iter()
            .map(|c| store.apply(c).unwrap().into())
            .collect();
        assert_eq!(
            store_results, v.expect.results,
            "{}：sqlite 每筆的結果",
            v.name
        );
        for want in &v.expect.memes {
            let id: MemeId = want["id"].as_str().unwrap().parse().unwrap();
            let got = store.meme(id).unwrap().expect("sqlite 看得到這張");
            assert_eq!(&summary(&got), want, "{}：sqlite 的 {id}", v.name);
        }
        for id in &v.expect.pending {
            assert_eq!(
                store.meme(*id).unwrap(),
                None,
                "{}：{id} 還沒收到 AddMeme",
                v.name
            );
            assert_eq!(lib.meme(*id), None);
        }
        let header: Value =
            serde_json::from_str(sync::dump(&store).unwrap().lines().next().unwrap()).unwrap();
        assert_eq!(
            header["memes"],
            v.expect.memes.len(),
            "{}：沒有多出來的圖",
            v.name
        );
        assert_eq!(header["pending"], v.expect.pending.len(), "{}", v.name);
    }
}

fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(v: &Value) {
    let parsed: T = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}：{v}"));
    assert_eq!(
        &serde_json::to_value(&parsed).unwrap(),
        v,
        "來回後 JSON 要一樣"
    );
}

#[test]
fn wire_examples_parse_into_the_protocol_types_and_back() {
    let text = std::fs::read_to_string(vectors_dir().join("wire.json")).unwrap();
    let w: Value = serde_json::from_str(&text).unwrap();
    round_trip::<Status>(&w["status_public"]);
    round_trip::<Status>(&w["status_paired"]);
    round_trip::<PairRequest>(&w["pair_request"]);
    round_trip::<PairRequest>(&w["pair_request_qr"]);
    for (key, want) in [("pair_request", "pin"), ("pair_request_qr", "pair_token")] {
        let req: PairRequest = serde_json::from_value(w[key].clone()).unwrap();
        let got = match req.secret().unwrap() {
            PairSecret::Pin(_) => "pin",
            PairSecret::PairToken(_) => "pair_token",
        };
        assert_eq!(got, want, "{key}");
    }
    round_trip::<PairResponse>(&w["pair_response"]);
    round_trip::<Page>(&w["page"]);
    round_trip::<PushRequest>(&w["push_request"]);
    round_trip::<PushResponse>(&w["push_response"]);
    round_trip::<MissingBlobs>(&w["missing_blobs"]);
    round_trip::<ErrorBody>(&w["error"]);
    assert_eq!(
        w.as_object().unwrap().len(),
        10,
        "wire.json 多了範例就在這裡加一行"
    );
}

#[test]
fn replies_from_a_computer_without_the_name_field_still_parse() {
    let text = std::fs::read_to_string(vectors_dir().join("wire.json")).unwrap();
    let w: Value = serde_json::from_str(&text).unwrap();
    for key in ["status_public", "status_paired"] {
        let mut old = w[key].clone();
        old.as_object_mut().unwrap().remove("name");
        let st: Status = serde_json::from_value(old).unwrap();
        assert_eq!(st.name, None, "{key}");
    }
    let mut old = w["pair_response"].clone();
    old.as_object_mut().unwrap().remove("name");
    let resp: PairResponse = serde_json::from_value(old).unwrap();
    assert_eq!(resp.name, None);
}
