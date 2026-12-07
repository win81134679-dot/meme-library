//! 另存新圖：畫成新的一張寫進庫（`render::save_edit`，原圖不動），再補上另存畫面填的標籤與備註。

use meme_core::edit::EditDoc;
use meme_core::ingest::Added;
use meme_core::model::{Op, Time};
use meme_core::render::{Renderer, SaveFormat, SaveStep, save_edit_with};
use meme_core::store::Store;
use meme_core::tags;

/// 另存畫面的格式鈕。GIF 只有動圖選得到，跟「自動」一樣存成會動的 GIF。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Auto,
    Jpeg,
    Gif,
}

impl Format {
    pub fn save_format(self) -> SaveFormat {
        match self {
            Format::Auto | Format::Gif => SaveFormat::Auto,
            Format::Jpeg => SaveFormat::Jpeg,
        }
    }
}

/// 另存畫面上填的東西。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SaveForm {
    pub tags: Vec<String>,
    pub note: String,
    pub format: Format,
    pub copy_after: bool,
    pub adding_tag: bool,
    pub tag_input: String,
}

impl SaveForm {
    /// 標籤沿用原圖、備註寫來源、格式自動、存好後順便複製。
    pub fn new(tags: Vec<String>, note: String) -> SaveForm {
        SaveForm {
            tags,
            note,
            format: Format::Auto,
            copy_after: true,
            adding_tag: false,
            tag_input: String::new(),
        }
    }

    pub fn add_tag(&mut self, name: &str) {
        let name = name.trim().trim_start_matches(['#', '＃']).trim();
        if !name.is_empty() && !self.tags.iter().any(|t| t == name) {
            self.tags.push(name.to_string());
        }
    }
}

/// 存進庫。一模一樣的圖已經在庫裡時（`Duplicate`）不碰那張的備註，只補標籤。
#[cfg(test)]
pub fn save(
    store: &mut Store,
    renderer: &Renderer,
    doc: &EditDoc,
    form: &SaveForm,
) -> Result<Added, String> {
    save_with(store, renderer, doc, form, &mut |_| {})
}

/// 同 [`save`]，一路回報走到哪一步。
pub fn save_with(
    store: &mut Store,
    renderer: &Renderer,
    doc: &EditDoc,
    form: &SaveForm,
    progress: &mut dyn FnMut(SaveStep),
) -> Result<Added, String> {
    let added = save_edit_with(store, renderer, doc, form.format.save_format(), progress)
        .map_err(|e| format!("存不下來：{e}"))?;
    let id = added.id();
    let now = Time::now();
    for t in &form.tags {
        tags::add(store, id, t, now).map_err(|e| format!("標籤存不進去：{e}"))?;
    }
    let note = form.note.trim();
    if !note.is_empty() && !matches!(added, Added::Duplicate(_)) {
        store
            .record(
                Op::SetNote {
                    id,
                    note: note.to_string(),
                },
                now,
            )
            .map_err(|e| format!("備註存不進去：{e}"))?;
    }
    Ok(added)
}

/// 背景另存：自己開一條庫的連線在別的執行緒畫、編碼、寫進庫，畫面照常更新並顯示走到哪。
pub struct Job {
    task: crate::services::Task<Result<Added, String>>,
    step: std::sync::Arc<std::sync::Mutex<SaveStep>>,
    pub copy_after: bool,
}

impl Job {
    pub fn start(
        ctx: &eframe::egui::Context,
        dir: std::path::PathBuf,
        doc: EditDoc,
        form: SaveForm,
    ) -> Job {
        let step = std::sync::Arc::new(std::sync::Mutex::new(SaveStep::Rendering));
        let (shared, repaint) = (step.clone(), ctx.clone());
        let copy_after = form.copy_after;
        let task = crate::services::Task::spawn(ctx, move || {
            let mut store = Store::open(&dir).map_err(|e| format!("開不了庫：{e}"))?;
            save_with(&mut store, super::renderer(), &doc, &form, &mut |s| {
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = s;
                repaint.request_repaint();
            })
        });
        Job {
            task,
            step,
            copy_after,
        }
    }

    pub fn poll(&self) -> Option<Result<Added, String>> {
        self.task.poll()
    }

    pub fn step(&self) -> SaveStep {
        *self.step.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// 另存中右下角那顆膠囊的字與進度（`None` 是轉圈、不知道比例）。
pub fn step_label(step: SaveStep) -> (String, Option<f32>) {
    match step {
        SaveStep::Rendering => ("正在畫…".into(), None),
        SaveStep::Encoding { done, total } => {
            let frac = done as f32 / total.max(1) as f32;
            (
                format!("GIF 編碼中 {}%", (frac * 100.0).round() as u32),
                Some(frac),
            )
        }
        SaveStep::Storing => ("正在存進庫…".into(), None),
    }
}

#[cfg(test)]
mod tests {
    use meme_core::edit::{Aspect, Base, Crop, EditOp, LayerId, NRect, Rgba, TextLayer};
    use meme_core::model::{MediaKind, Sha256, Source};

    use super::*;
    use crate::catalog::{Catalog, Order};

    fn renderer() -> Renderer {
        Renderer::with_fonts_dir(super::super::fonts_dir())
    }

    #[test]
    fn saving_adds_a_new_picture_linked_to_the_original() {
        let (tmp, mut store, ids) = crate::catalog::tests::library(2);
        let original = ids[0];
        tags::add(&mut store, original, "上班", Time::now()).unwrap();
        let before = store.meme(original).unwrap().unwrap();
        let blob = std::fs::read(store.blob_path(&before.facts.sha256, before.facts.kind)).unwrap();
        let cat = Catalog::open(tmp.path()).unwrap();
        let count = cat.live(Order::Added).unwrap().len();

        let mut text = TextLayer::new(LayerId(0), "我已經下班了");
        text.color = Rgba::opaque(0xFF, 0xD6, 0x0A);
        let doc = EditDoc::new(
            Base::Single { meme: original },
            vec![
                EditOp::AddText(text),
                EditOp::Crop(Crop {
                    rect: NRect::new(0.0, 0.0, 30.0 / 40.0, 1.0).unwrap(),
                    aspect: Aspect::Square,
                    ..Crop::identity()
                }),
            ],
        )
        .unwrap();
        let mut form = SaveForm::new(vec!["上班".into()], "從「這張圖」改的".into());
        form.add_tag("#下班");
        form.add_tag("上班");
        let added = save(&mut store, &renderer(), &doc, &form).unwrap();
        let Added::New(new_id) = added else {
            panic!("第一次另存是新的一張：{added:?}");
        };

        let live = cat.live(Order::Added).unwrap();
        assert_eq!(live.len(), count + 1, "庫裡多一張");
        assert_eq!(live[0].id(), new_id, "新圖排在最前面");
        let m = store.meme(new_id).unwrap().unwrap();
        assert_eq!(m.facts.source, Source::Editor);
        assert_eq!(m.facts.kind, MediaKind::Png);
        assert_eq!((m.facts.width, m.facts.height), (30, 30), "裁成 1:1");
        let derived = m.facts.derived_from.as_ref().expect("記得從哪張改的");
        assert_eq!(derived.from, original, "derived_from 指回原圖");
        assert_eq!(derived.edit_doc, doc, "編輯文件跟著存，之後能再打開來改");
        let names: Vec<&str> = m.tags.iter().map(|t| t.as_str()).collect();
        assert_eq!(names, ["上班", "下班"], "標籤沿用原圖，加的也在，不重複");
        assert_eq!(m.note, "從「這張圖」改的");
        assert_eq!(
            cat.derived_from(original).unwrap(),
            vec![new_id],
            "詳細面板的「改過的版本」找得到"
        );

        let after = store.meme(original).unwrap().unwrap();
        assert_eq!(after.facts.sha256, before.facts.sha256);
        assert_eq!(
            std::fs::read(store.blob_path(&after.facts.sha256, after.facts.kind)).unwrap(),
            blob,
            "原圖的檔一個位元都沒變"
        );
        assert_eq!(Sha256::of(&blob), before.facts.sha256);

        let again = save(&mut store, &renderer(), &doc, &SaveForm::default()).unwrap();
        assert_eq!(
            again,
            Added::Duplicate(new_id),
            "同樣的編輯再存一次：認得是同一張"
        );
        assert_eq!(
            cat.live(Order::Added).unwrap().len(),
            count + 1,
            "沒有多一張"
        );
    }

    #[test]
    fn the_progress_pill_reads_like_the_mockup() {
        assert_eq!(
            step_label(SaveStep::Encoding {
                done: 30,
                total: 48
            }),
            ("GIF 編碼中 63%".to_string(), Some(0.625))
        );
        assert_eq!(step_label(SaveStep::Rendering).1, None);
        assert_eq!(
            step_label(SaveStep::Encoding { done: 0, total: 0 }).0,
            "GIF 編碼中 0%"
        );
    }

    #[test]
    fn jpeg_is_used_when_chosen() {
        let (_tmp, mut store, ids) = crate::catalog::tests::library(1);
        let doc = EditDoc::new(
            Base::Single { meme: ids[0] },
            vec![EditOp::AddText(TextLayer::new(LayerId(0), "收到"))],
        )
        .unwrap();
        let form = SaveForm {
            format: Format::Jpeg,
            ..SaveForm::default()
        };
        let added = save(&mut store, &renderer(), &doc, &form).unwrap();
        let m = store.meme(added.id()).unwrap().unwrap();
        assert_eq!(m.facts.kind, MediaKind::Jpeg);
        assert_eq!(m.note, "", "沒填備註就不寫");
    }
}
