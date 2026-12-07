//! IG 式編輯器（M9）：在詳細面板或圖牆按「編輯」打開，蓋住整個視窗。加字、裁切旋轉、拼圖、GIF 加字與速度、
//! 去掉原本的字，最後「複製」或「另存新圖」，原圖永遠不改。
//!
//! 狀態只有一份正本：`EditSession`（底圖＋操作＋復原游標）。工具畫面（打字、裁切、去字）各自拿一份暫存，
//! 按「完成」才變成一筆 `EditOp` 推進去，所以每個工具做一次就是一步復原。拖字、拖控制點的中間過程放在
//! `live`，放開才記。規則都在 [`logic`]，這裡只管把滑鼠與鍵盤接上去、把結果畫出來。

mod canvas;
mod chrome;
mod collage;
mod crop;
mod dialogs;
mod erase;
mod logic;
mod preview;
mod save;
pub mod shots;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use eframe::egui::{self, Ui};
use meme_core::edit::{Base, EditDoc, EditOp, EditSession, LayerId, TextLayer};
use meme_core::ingest::Added;
use meme_core::model::{MemeId, OcrText};
use meme_core::render::Renderer;

use crate::app::App;
use crate::nav::Section;

use self::logic::{EraseDraft, Frac, Gesture, Playback, Snap, TextDraft};
use self::preview::Preview;
use self::save::SaveForm;
pub use self::shots::Shot;

const APP_NAME: &str = "梗圖庫";

/// 字型資料夾：安裝後在 exe 旁的 `fonts\`；開發時往上找 repo 的 `assets\fonts\`。
pub fn fonts_dir() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(|e| e.parent());
    if let Some(d) = dir {
        let installed = d.join("fonts");
        if installed.is_dir() {
            return installed;
        }
        for up in d.ancestors() {
            let repo = up.join("assets").join("fonts");
            if repo.join("NotoSansTC-Black.otf").is_file() {
                return repo;
            }
        }
        return installed;
    }
    PathBuf::from("fonts")
}

/// 整個程式共用一個；字型用到才讀（一個檔 5–15 MB），讀過就留著。
pub fn renderer() -> &'static Renderer {
    static R: OnceLock<Renderer> = OnceLock::new();
    R.get_or_init(|| Renderer::with_fonts_dir(fonts_dir()))
}

/// 目前在哪個工具。蓋在上面的對話框另外放在 [`Modal`]。
enum Tool {
    Idle,
    Text(TextDraft),
    Crop(crop::CropState),
    Erase(EraseDraft),
}

/// 關掉的請求從哪來：編輯器的關閉鈕（回圖牆）或視窗的 X（整個程式關掉）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    Editor,
    Window,
}

enum Modal {
    None,
    Save(SaveForm),
    Discard(Exit),
    /// 另存在背景跑（48 格 GIF 要一兩秒）：畫面照常更新，右下角顯示進度，其他操作先擋住。
    Saving(save::Job),
}

/// 去字之後的提示：補得乾不乾淨、去掉的範圍（「在這裡打新的字」用）。
#[derive(Debug, Clone, PartialEq)]
struct EraseNote {
    clean: bool,
    bounds: Option<Frac>,
    /// 「已去掉 2 段字」「已去掉塗到的地方」。
    done: String,
}

/// 拖 GIF 影格條的哪裡。
#[derive(Debug, Clone, PartialEq)]
enum StripDrag {
    Seek,
    Start(TextLayer),
    End(TextLayer),
}

/// 這一格畫完之後要主視窗做的事。
enum Outcome {
    Stay,
    Close(Exit),
    Saved { added: Added, copied: bool },
}

pub struct Editor {
    id: MemeId,
    session: EditSession,
    opened: EditDoc,
    title: String,
    preview: Preview,
    tool: Tool,
    modal: Modal,
    selected: Option<LayerId>,
    gesture: Option<Gesture>,
    /// 拖動中的那段字（放開才記進 session）。
    live: Option<TextLayer>,
    /// 滾輪縮放開始時那段字的樣子；停一下才記成一步。
    wheel_start: Option<(TextLayer, Instant)>,
    snap: Snap,
    over_trash: bool,
    cell: Option<usize>,
    cell_adjust: bool,
    cell_drag: Option<(meme_core::edit::Cell, egui::Pos2)>,
    picker_query: String,
    picker_cache: Option<(String, Vec<MemeId>)>,
    /// 滾輪縮放格子中的倍率，停一下才重拼。
    cell_zoom: Option<(f32, Instant)>,
    playback: Playback,
    last_tick: Instant,
    strip_drag: Option<StripDrag>,
    note: Option<EraseNote>,
    /// 原圖 OCR 找到的字框（比例座標），去字的「自動找字」用。
    ocr: Vec<Frac>,
    ocr_state: OcrText,
    chips: Option<Vec<canvas::Chip>>,
    focus_text: bool,
    /// 截圖用：當作空白鍵按著。
    peek_forced: bool,
    headless: bool,
}

fn title_and_ocr(app: &App, base: &Base) -> (Vec<Frac>, OcrText) {
    let Base::Single { meme } = base else {
        return (Vec::new(), OcrText::NotRun);
    };
    let Ok(Some(m)) = app.store.meme(*meme) else {
        return (Vec::new(), OcrText::NotRun);
    };
    let dims = [m.facts.width, m.facts.height];
    let boxes = match &m.ocr {
        OcrText::Text(lines) => lines
            .iter()
            .map(|l| logic::ocr_box(l.rect.x, l.rect.y, l.rect.w, l.rect.h, dims))
            .collect(),
        _ => Vec::new(),
    };
    (boxes, m.ocr.clone())
}

impl Editor {
    /// 打開一張圖。改過的版本（有 `derived_from`）接著原本的編輯文件，可以一路復原回原圖；原圖讀不到就從這張開始。
    fn open(app: &App, id: MemeId) -> Result<Editor, String> {
        let meme = app
            .store
            .meme(id)
            .map_err(|e| e.to_string())?
            .ok_or("庫裡沒有這張圖")?;
        let title = crate::clip::title_of(&meme);
        let resumed = meme.facts.derived_from.as_ref().and_then(|d| {
            let s = EditSession::resume(d.edit_doc.clone());
            let base = renderer().load_base(s.base(), &app.store).ok()?;
            Some((s, base))
        });
        let (session, base) = match resumed {
            Some(x) => x,
            None => {
                let s = EditSession::new(Base::Single { meme: id }).map_err(|e| e.to_string())?;
                let base = renderer()
                    .load_base(s.base(), &app.store)
                    .map_err(|e| format!("打不開這張圖：{e}"))?;
                (s, base)
            }
        };
        let (ocr, ocr_state) = title_and_ocr(app, session.base());
        let mut preview = Preview::new(&app.ctx, &base);
        preview.sync(&app.ctx, &session.scene().raster);
        let opened = session.doc();
        Ok(Editor {
            id,
            opened,
            session,
            title,
            preview,
            tool: Tool::Idle,
            modal: Modal::None,
            selected: None,
            gesture: None,
            live: None,
            wheel_start: None,
            snap: Snap::default(),
            over_trash: false,
            cell: None,
            cell_adjust: false,
            cell_drag: None,
            picker_query: String::new(),
            picker_cache: None,
            cell_zoom: None,
            playback: Playback::default(),
            last_tick: Instant::now(),
            strip_drag: None,
            note: None,
            ocr,
            ocr_state,
            chips: None,
            focus_text: false,
            peek_forced: false,
            headless: app.headless,
        })
    }

    fn window_title(&self) -> String {
        if let Base::Collage(c) = self.session.base() {
            return format!("編輯 · 拼圖（{} 張）", c.filled().count());
        }
        if self.preview.animated() {
            return format!(
                "編輯 · {}（GIF · {} 格）",
                self.title,
                self.preview.frames.len()
            );
        }
        format!("編輯 · {}", self.title)
    }

    #[cfg(test)]
    pub fn base(&self) -> &Base {
        self.session.base()
    }

    fn is_collage(&self) -> bool {
        matches!(self.session.base(), Base::Collage(_))
    }

    /// 推一筆操作；不合法的（理論上畫面擋掉了）只提示，不改狀態。
    fn push(&mut self, app: &mut App, op: EditOp) {
        if let Err(e) = self.session.push(op) {
            app.notify(format!("這一步做不了：{e}"));
        }
        self.after_change(app);
    }

    fn after_change(&mut self, app: &App) {
        self.preview.sync(&app.ctx, &self.session.scene().raster);
        let layers = self.session.layers();
        if self.selected.is_some_and(|id| !layers.contains_key(&id)) {
            self.selected = None;
        }
        let keep: Vec<LayerId> = layers.keys().copied().collect();
        self.preview.retain(&keep);
    }

    fn undo(&mut self, app: &App) {
        if self.session.undo() {
            self.note = None;
            self.after_change(app);
        }
    }

    fn redo(&mut self, app: &App) {
        if self.session.redo() {
            self.after_change(app);
        }
    }

    /// 換底圖（拼圖的版型、格子）。底圖不是一筆操作，不進復原（`EditSession::set_base`）。
    fn set_base(&mut self, app: &mut App, base: Base) {
        let loaded = renderer().load_base(&base, &app.store);
        match (self.session.set_base(base), loaded) {
            (Ok(()), Ok(anim)) => {
                self.preview = Preview::new(&app.ctx, &anim);
                self.preview.sync(&app.ctx, &self.session.scene().raster);
                app.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Title(self.window_title()));
            }
            (Err(e), _) => app.notify(format!("拼不起來：{e}")),
            (_, Err(e)) => app.notify(format!("讀不到圖：{e}")),
        }
    }

    /// 「複製」：目前的結果（原尺寸）放進剪貼簿，不存。動圖另寫一個 GIF 檔讓接受檔案的 App 貼成會動的。
    fn copy(&mut self, app: &mut App) {
        let doc = self.session.doc();
        let sink = app.resident.sink;
        let copied = if self.preview.animated() {
            renderer()
                .render_all(&doc, &app.store)
                .and_then(|r| meme_core::render::encode(r, meme_core::render::SaveFormat::Auto))
                .map_err(|e| e.to_string())
                .and_then(|enc| crate::clip::copy_animation(&app.dir, &enc.bytes, sink))
                .map(|_| "已複製動圖，到聊天視窗按 Ctrl+V 貼上（Discord 會貼成會動的 GIF）")
        } else {
            renderer()
                .render(&doc, &app.store)
                .map_err(|e| e.to_string())
                .and_then(|img| crate::clip::copy_rgba(&img, sink))
                .map(|()| "已複製，到聊天視窗按 Ctrl+V 貼上")
        };
        match copied {
            Ok(text) => app.notify(text),
            Err(e) => app.notify(format!("複製不了：{e}")),
        }
    }

    fn save_form(&self, app: &App) -> SaveForm {
        let primary = self.session.base().primary();
        let tags = app
            .store
            .meme(primary)
            .ok()
            .flatten()
            .map(|m| m.tags.iter().map(|t| t.as_str().to_string()).collect())
            .unwrap_or_default();
        SaveForm::new(tags, logic::default_note(&self.title))
    }

    /// 另存：交給背景執行緒，畫面換成「存檔中」。
    fn save(&mut self, app: &mut App, form: &SaveForm) -> Outcome {
        let job = save::Job::start(&app.ctx, app.dir.clone(), self.session.doc(), form.clone());
        self.modal = Modal::Saving(job);
        Outcome::Stay
    }

    /// 背景另存做完了：要順便複製就在畫面執行緒複製（剪貼簿要在這裡開），回圖牆。
    fn saved(&mut self, app: &mut App, result: Result<Added, String>, copy_after: bool) -> Outcome {
        match result {
            Ok(added) => {
                let copied = copy_after
                    && crate::clip::copy_meme(
                        &mut app.store,
                        added.id(),
                        app.resident.sink,
                        app.config.attach_file,
                    )
                    .is_ok();
                Outcome::Saved { added, copied }
            }
            Err(e) => {
                app.notify(e);
                Outcome::Stay
            }
        }
    }

    fn saving(&self) -> bool {
        matches!(self.modal, Modal::Saving(_))
    }

    /// 關閉鈕、Esc、視窗的 X：改過就先問。存檔中不關（存完會自己回圖牆）。
    fn request_close(&mut self, exit: Exit) -> Outcome {
        if self.saving() {
            return Outcome::Stay;
        }
        if logic::discard_prompt(&self.session, &self.opened).is_some() {
            self.modal = Modal::Discard(exit);
            Outcome::Stay
        } else {
            Outcome::Close(exit)
        }
    }

    fn ui(&mut self, app: &mut App, ui: &mut Ui) -> Outcome {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested())
            && matches!(self.modal, Modal::None)
            && logic::discard_prompt(&self.session, &self.opened).is_some()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.modal = Modal::Discard(Exit::Window);
        }
        let mut out = Outcome::Stay;
        let saving = self.saving();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(chrome::BG))
            .show(ui, |ui| {
                if saving {
                    // 只擋操作、不把畫面調淡：調淡會讓圖後面的透明格子透出來，看起來像圖壞了；進度看右下角那顆。
                    // disable() 當下就照 disabled_alpha 設定淡化，所以要先改。
                    ui.visuals_mut().disabled_alpha = 1.0;
                    ui.disable();
                }
                let full = ui.max_rect();
                out = match &self.tool {
                    Tool::Idle if self.is_collage() => self.collage_screen(app, ui, full),
                    Tool::Idle => self.idle_screen(app, ui, full),
                    Tool::Text(_) => self.text_screen(app, ui, full),
                    Tool::Crop(_) => self.crop_screen(app, ui, full),
                    Tool::Erase(_) => self.erase_screen(app, ui, full),
                };
            });
        if let Some(o) = self.modal_ui(app, &ctx) {
            out = o;
        }
        out
    }
}

/// 截圖、量測時一開始要打開哪一張（`--page editor`）：照 `--editor-state` 挑 GIF 或靜態圖。
pub fn start_id(app: &App) -> Option<MemeId> {
    let want_gif = matches!(app.editor_shot, Some(Shot::Gif | Shot::Saving));
    app.shown
        .iter()
        .map(|&i| &app.all[i])
        .find(|it| (it.facts.kind == meme_core::model::MediaKind::Gif) == want_gif)
        .or_else(|| app.shown.first().map(|&i| &app.all[i]))
        .map(|it| it.id())
}

/// 主視窗的進入點：`app.nav.editor()` 是 `Some(id)` 時每一格呼叫。
pub fn draw(app: &mut App, ui: &mut Ui, id: MemeId) {
    if app.editor.as_ref().map(|e| e.id) != Some(id) {
        release(app);
        match Editor::open(app, id) {
            Ok(mut ed) => {
                if let Some(ids) = app.pending_collage.take() {
                    ed.collage_of(app, &ids);
                }
                app.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Title(ed.window_title()));
                if let Some(shot) = app.editor_shot.take() {
                    shots::apply(&mut ed, app, shot);
                }
                app.editor = Some(ed);
            }
            Err(e) => {
                app.notify(e);
                app.nav.back();
                return;
            }
        }
    }
    let Some(mut ed) = app.editor.take() else {
        return;
    };
    let out = ed.ui(app, ui);
    app.editor = Some(ed);
    match out {
        Outcome::Stay => {}
        Outcome::Close(exit) => {
            release(app);
            app.nav.back();
            if exit == Exit::Window {
                app.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        Outcome::Saved { added, copied } => {
            release(app);
            let id = added.id();
            app.notify(logic::saved_message(&added, copied));
            app.query.clear();
            app.filter = Default::default();
            app.reload();
            app.flash.insert(id, Instant::now());
            app.nav.go(Section::Wall);
            app.nav.select(id);
            app.scroll_to_top = true;
        }
    }
}

/// 編輯器關掉了（任何原因）：丟掉狀態、視窗標題改回來。
pub fn release(app: &mut App) {
    if app.editor.take().is_some() {
        app.ctx
            .send_viewport_cmd(egui::ViewportCommand::Title(APP_NAME.into()));
    }
}
