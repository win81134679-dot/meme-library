r"""產生 docs\vectors\ 的同步測試向量（Rust 與 Kotlin 共用）。每個向量的預期值是照 docs\資料形狀.md 的衝突規則手寫的，
不是跑程式得來；改規則時改這裡的預期值，再重產：

    <office venv>\python.exe tools\make_sync_vectors.py docs\vectors
"""
import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)

PC = "01KC0PCPC000000000000000PC"
PH = "phone-1"
A = "01KC0000000000000000000007"
B = "01KC0000000000000000000008"
C = "01KC0000000000000000000009"
AB = "ab" * 32
CD = "cd" * 32
T0 = 1765000000000


def ch(device, seq, lam, op):
    return {"seq": seq, "device": device, "lamport": lam, "at": T0 + lam * 1000, "op": op}


def add(id_, sha=AB):
    return {"type": "add_meme", "id": id_, "sha256": sha, "phash": "0000000000000001", "kind": "png",
            "width": 10, "height": 10, "bytes": 100, "added_at": T0, "source": {"type": "clipboard"},
            "derived_from": None}


def meme(id_, sha=AB, note="", tags=(), favorite=False, use_count=0, last_used_at=None, deleted_at=None):
    return {"id": id_, "sha256": sha, "note": note, "tags": list(tags), "favorite": favorite,
            "use_count": use_count, "last_used_at": last_used_at, "deleted_at": deleted_at}


def write(name, description, changes, results, memes, pending=()):
    assert len(changes) == len(results), name
    doc = {"name": name, "description": description, "changes": changes,
           "expect": {"results": results, "memes": memes, "pending": list(pending)}}
    (out / f"{name}.json").write_bytes((json.dumps(doc, ensure_ascii=False, indent=1) + "\n").encode())


N = "new"
D = "duplicate"

write("basic", "一張圖從收進來到加備註、標籤、收藏、被用一次。",
      [ch(PC, 1, 1, add(A)),
       ch(PC, 2, 2, {"type": "set_note", "id": A, "note": "週五下午"}),
       ch(PC, 3, 3, {"type": "tag_add", "id": A, "tag": "加班"}),
       ch(PC, 4, 4, {"type": "set_favorite", "id": A, "on": True}),
       ch(PH, 1, 5, {"type": "used", "id": A, "at": T0 + 5000})],
      [N] * 5,
      [meme(A, note="週五下午", tags=["加班"], favorite=True, use_count=1, last_used_at=T0 + 5000)])

write("out_of_order", "手機的改動比 AddMeme 先到、舊的備註比新的晚到；從沒收過 AddMeme 的圖一直是 pending。",
      [ch(PH, 2, 4, {"type": "tag_add", "id": A, "tag": "早到"}),
       ch(PH, 3, 6, {"type": "set_note", "id": A, "note": "新的"}),
       ch(PC, 1, 1, add(A)),
       ch(PH, 1, 3, {"type": "set_note", "id": A, "note": "舊的"}),
       ch(PC, 2, 5, {"type": "set_favorite", "id": A, "on": True}),
       ch(PH, 4, 7, {"type": "tag_add", "id": B, "tag": "沒來"})],
      [N] * 6,
      [meme(A, note="新的", tags=["早到"], favorite=True)],
      pending=[B])

write("replay", "同一筆 (device, seq) 再來就是 duplicate，內容不同也一樣；Used 不會重複計算。",
      [ch(PC, 1, 1, add(A)),
       ch(PH, 1, 2, {"type": "used", "id": A, "at": T0 + 2000}),
       ch(PH, 2, 3, {"type": "tag_add", "id": A, "tag": "加班"}),
       ch(PH, 1, 2, {"type": "used", "id": A, "at": T0 + 2000}),
       ch(PH, 2, 3, {"type": "tag_add", "id": A, "tag": "加班"}),
       ch(PC, 1, 1, add(A)),
       ch(PH, 2, 9, {"type": "tag_remove", "id": A, "tag": "加班"})],
      [N, N, N, D, D, D, D],
      [meme(A, tags=["加班"], use_count=1, last_used_at=T0 + 2000)])

tie = [ch(PC, 1, 1, add(A)),
       ch("phone-a", 1, 5, {"type": "set_note", "id": A, "note": "a 寫的"}),
       ch("phone-b", 1, 5, {"type": "set_note", "id": A, "note": "b 寫的"}),
       ch("phone-b", 2, 6, {"type": "tag_add", "id": A, "tag": "x"}),
       ch("phone-a", 2, 6, {"type": "tag_remove", "id": A, "tag": "x"}),
       ch("phone-a", 3, 7, {"type": "set_favorite", "id": A, "on": True}),
       ch("phone-b", 3, 7, {"type": "set_favorite", "id": A, "on": False})]
tie_expect = [meme(A, note="b 寫的", tags=["x"], favorite=False)]
write("lamport_tie", "lamport 相同時裝置 id（位元組順序）大的贏：phone-b > phone-a。",
      tie, [N] * 7, tie_expect)
write("lamport_tie_reversed", "跟 lamport_tie 同一批 Change，每組平手的兩筆對調順序，結果相同。",
      [tie[i] for i in (0, 2, 1, 4, 3, 6, 5)], [N] * 7, tie_expect)

write("tombstone_then_tag", "刪除之後才到的標籤與備註照存，圖在回收區（deleted_at 是 Delete 那筆的 at）。",
      [ch(PC, 1, 1, add(A)),
       ch(PC, 2, 2, {"type": "delete", "id": A}),
       ch(PH, 1, 3, {"type": "tag_add", "id": A, "tag": "墳碑後"}),
       ch(PH, 2, 4, {"type": "set_note", "id": A, "note": "刪掉後寫的"})],
      [N] * 4,
      [meme(A, note="刪掉後寫的", tags=["墳碑後"], deleted_at=T0 + 2000)])

write("restore", "Restore 比 Delete 新就回到圖牆、墳碑期間的標籤看得到；比 Delete 舊的 Restore 無效。",
      [ch(PC, 1, 1, add(A)),
       ch(PC, 2, 2, add(B, CD)),
       ch(PC, 3, 3, {"type": "delete", "id": A}),
       ch(PH, 1, 4, {"type": "tag_add", "id": A, "tag": "加班"}),
       ch(PC, 4, 5, {"type": "restore", "id": A}),
       ch(PC, 5, 8, {"type": "delete", "id": B}),
       ch(PH, 2, 6, {"type": "restore", "id": B})],
      [N] * 7,
      [meme(A, tags=["加班"]), meme(B, sha=CD, deleted_at=T0 + 8000)])

write("tag_remove_beats_late_old_add", "TagRemove 留下的 false 擋住晚到的舊 TagAdd；新的 TagAdd 照常加。",
      [ch(PC, 1, 1, add(A)),
       ch(PC, 2, 5, {"type": "tag_add", "id": A, "tag": "心累"}),
       ch(PC, 3, 6, {"type": "tag_remove", "id": A, "tag": "心累"}),
       ch(PH, 1, 4, {"type": "tag_add", "id": A, "tag": "心累"}),
       ch(PH, 2, 7, {"type": "tag_add", "id": A, "tag": "週五"})],
      [N] * 5,
      [meme(A, tags=["週五"])])

write("same_sha_two_ids", "同一張圖在兩台各自收進來（同 sha256、不同 id）：兩張都留，各自的標籤不混。",
      [ch(PC, 1, 1, add(A)),
       ch(PH, 1, 1, add(C)),
       ch(PH, 2, 2, {"type": "tag_add", "id": C, "tag": "手機收的"})],
      [N] * 3,
      [meme(A), meme(C, tags=["手機收的"])])

write("duplicate_add_meme_same_id", "同一個 id 出現兩份 AddMeme：留 stamp 小的那份（lamport 2 的電腦那份）。",
      [ch(PH, 1, 3, add(A, CD)),
       ch(PC, 1, 2, add(A, AB))],
      [N, N],
      [meme(A, sha=AB)])

wire = {
    "status_public": {"app": "meme", "protocol": 1, "version": "0.1.0", "device": PC, "name": "我的電腦", "paired": False,
                      "head": None, "have_from_you": None},
    "status_paired": {"app": "meme", "protocol": 1, "version": "0.1.0", "device": PC, "name": "我的電腦", "paired": True,
                      "head": 1234, "have_from_you": 17},
    "pair_request": {"pin": "042137", "device": PH, "name": "Pixel 9"},
    "pair_request_qr": {"pair_token": "example-pair-token-0123456789abcdefghijklmn", "device": PH, "name": "Pixel 9"},
    "pair_response": {"token": "0f" * 32, "device": PC, "name": "我的電腦"},
    "page": {"changes": [ch(PC, 1, 1, add(A)), ch(PH, 1, 2, {"type": "used", "id": A, "at": T0 + 2000})],
             "next": 2, "head": 9, "more": True},
    "push_request": {"changes": [ch(PH, 2, 3, {"type": "tag_add", "id": A, "tag": "加班"})]},
    "push_response": {"results": ["new", "duplicate"]},
    "missing_blobs": {"missing": [AB, CD]},
    "error": {"error": "unauthorized", "message": "沒有配對或權杖失效"},
}
(out / "wire.json").write_bytes((json.dumps(wire, ensure_ascii=False, indent=1) + "\n").encode())
print("ok", len(list(out.iterdir())))
