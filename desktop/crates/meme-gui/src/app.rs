//! 主視窗的狀態與動作。畫面程式（`ui\`）只讀這裡的欄位、呼叫這裡的方法；每個寫入都走 meme-core。

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, TextureHandle, TextureOptions};
use meme_core::model::{Meme, MemeId, Op, Time};
use meme_core::ocr::{LanguageStatus, OcrWorker};
use meme_core::search::{self, FieldMatch, Query, Term};
use meme_core::store::{OcrCounts, Store};
use meme_core::tags;
use meme_core::token::{self, PairedDevice, Pin};

use crate::select::{BatchTags, Selection};

use crate::args::{Action, Args, Bench, ForcedTheme, PageArg};
use crate::catalog::{Catalog, Item, Order};
use crate::config::{ConfigFile, GuiConfig, ThemeChoice};
use crate::import::{self, Input, Job, NearChoice, NearPrompt, Progress};
use crate::layout::{self, Layout};
use crate::nav::{Nav, RecentTab, Section};
use crate::quick::Quick;
use crate::resident::{Resident, Start};
use crate::services::{Binding, Server, ServerState, Task};
use crate::thumbs::{Key, Request, Thumbs};

pub const GAP: f32 = 8.0;
const SNACK_FOR: Duration = Duration::from_millis(4500);
pub const COPIED_FOR: Duration = Duration::from_millis(1200);
pub const FLASH_FOR: Duration = Duration::from_millis(1600);
const POLL_EVERY: Duration = Duration::from_secs(1);
const CLOUD_EVERY: Duration = Duration::from_secs(10 * 60);
const SEARCH_LIMIT: usize = 5000;
const RECENT_LIMIT: usize = 200;
const SCREENSHOT_MAX_WAIT: Duration = Duration::from_secs(20);
pub const BENCH_FOR: Duration = Duration::from_secs(10);

pub static EXIT_CODE: AtomicU8 = AtomicU8::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub favorite: bool,
    pub gif: bool,
    pub tags: Vec<String>,
    /// 「改過的版本」：只看從這張改出來的圖。
    pub derived_of: Option<MemeId>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }
}

pub enum SnackAction {
    UndoDelete(MemeId),
    UndoDeleteMany(Vec<MemeId>),
}

pub struct Snack {
    pub text: String,
    pub action: Option<SnackAction>,
    pub at: Instant,
}

/// 詳細面板正在看的那張。
pub struct Detail {
    pub id: MemeId,
    pub meme: Meme,
    pub note: String,
    pub adding_tag: bool,
    pub tag_input: String,
    pub ocr_open: bool,
    pub derived: Vec<MemeId>,
}

pub enum Dialog {
    EmptyTrash(usize),
    /// 移除一台手機的配對（它要重新配對才能再同步）。
    Unpair(PairedDevice),
    /// 修正「圖裡的字」：正在改的那張與文字框內容。
    EditOcr(MemeId, String),
}

pub struct Pairing {
    pub pin: Pin,
    pub expires: Time,
    pub qr: Option<TextureHandle>,
    pub has_secret: bool,
    pub addrs: Vec<SocketAddr>,
    pub error: Option<String>,
}

/// 設定頁雲端表單裡正在打的值（存檔前不動 `GuiConfig`）。
#[derive(Default)]
pub struct CloudForm {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret: String,
    pub virtual_host: bool,
    pub show_secret: bool,
}

pub struct CloudState {
    pub form: CloudForm,
    pub test: Option<Task<Result<(), String>>>,
    pub sync: Option<Task<Result<String, String>>>,
    pub status: Option<Result<String, String>>,
    pub last_sync: Option<Instant>,
}

pub struct Debug {
    pub actions: VecDeque<Action>,
    pub awaiting_drop: Option<Instant>,
    /// `--do wait=<毫秒>`：等到這個時間再做下一件（拍淡入、打勾這類有時間的畫面）。
    pub wait_until: Option<Instant>,
    /// `--do point=<n>`：截圖時把（離屏視窗自己的）游標放在這張圖上，拍滑過才出現的按鈕。
    pub point_at: Option<MemeId>,
    pub idle_frames: u32,
    pub frames: u32,
    pub started: Instant,
    pub requested: bool,
    pub done: Arc<AtomicBool>,
    pub screenshot: Option<PathBuf>,
    pub dump_visible: bool,
    pub timing: bool,
    pub bench: Option<Bench>,
    /// `--quick`：截圖由面板那個視窗拍，主視窗不拍。
    pub quick: bool,
    /// 截圖、量測、測試時不發系統通知，改記在這裡（也印一行 `system_notify`）。
    pub notices: Vec<(String, String)>,
}

pub struct BenchRun {
    pub started: Instant,
    pub last: Instant,
    pub frames: Vec<f32>,
    pub max_scroll: f32,
    pub tiles: usize,
    /// 這一格有上傳縮圖的那些格的時間（用來看掉格是不是上傳造成的）。
    pub upload_frames: Vec<f32>,
    pub last_uploads: usize,
}

pub struct App {
    pub ctx: egui::Context,
    pub dir: PathBuf,
    pub store: Store,
    pub cat: Catalog,
    pub nav: Nav,
    pub query: String,
    pub filter: Filter,
    pub order: Order,
    pub all: Vec<Item>,
    index: HashMap<MemeId, usize>,
    /// `all` 的索引，照畫面顯示的順序（搜尋時是相關度順序）。
    pub shown: Vec<usize>,
    pub hits: HashMap<MemeId, Vec<FieldMatch>>,
    shown_key: Option<(String, Filter, Order, u64)>,
    rev: u64,
    pub tags: Vec<(String, u64)>,
    layout_key: (u64, u32, u32),
    pub layout: Layout,
    pub thumbs: Thumbs,
    pub detail: Option<Detail>,
    pub recent_used: Vec<Item>,
    pub recent_added: Vec<Item>,
    pub trash: Vec<Item>,
    pub snack: Option<Snack>,
    pub copied: Option<(MemeId, Instant)>,
    pub flash: HashMap<MemeId, Instant>,
    pub job: Option<Job>,
    queued_inputs: Vec<Input>,
    pub near: VecDeque<NearPrompt>,
    pub near_choice: NearChoice,
    pub near_same_for_rest: bool,
    near_auto: Option<NearChoice>,
    pub report: Option<Progress>,
    pub dialog: Option<Dialog>,
    pub config: GuiConfig,
    config_file: ConfigFile,
    pub config_warning: Option<String>,
    forced_theme: Option<ForcedTheme>,
    pub cloud: CloudState,
    pub pairing: Option<Pairing>,
    pub qr_hidden: bool,
    pub server: Server,
    /// 伺服器收到手機帶來的新東西時設起來；下一格重讀清單、重試讀不到的縮圖。
    pub sync_arrived: Arc<AtomicBool>,
    ocr: Option<OcrWorker>,
    pub ocr_lang: Result<LanguageStatus, String>,
    pub ocr_counts: OcrCounts,
    pub usage: crate::catalog::Usage,
    pub devices: Vec<PairedDevice>,
    /// 設定頁「電腦名稱」框裡正在打的字（按儲存才寫進庫）。
    pub pc_name_input: String,
    /// 圖牆的多選（桌面-03）；空的就不在多選模式。
    pub selection: Selection,
    /// 多選列「加標籤」的浮動面板。
    pub batch_tags: Option<BatchTags>,
    /// 浮動面板掛在「加標籤」按鈕下面：上一格畫出來的按鈕左下角。
    pub batch_anchor: Option<egui::Pos2>,
    /// 多選列「拼成一張」：編輯器打開後把這幾張排成拼圖。
    pub pending_collage: Option<Vec<MemeId>>,
    /// 拖檔案到視窗上方、還沒放開（OLE 拖放才知道）：要加入幾個項目。
    pub drag_hover: Option<crate::dropfiles::Hover>,
    /// 設定頁「重建縮圖」在背景跑。
    pub rebuild: Option<Task<Result<usize, String>>>,
    pub demo: bool,
    pub headless: bool,
    pub force_first_run: bool,
    pub show_states: bool,
    pub other_instance: bool,
    pub settings_query: String,
    pub focus_search: bool,
    pub scroll_to_top: bool,
    head: i64,
    last_poll: Instant,
    dirty: bool,
    pub visible: Vec<MemeId>,
    pub debug: Debug,
    pub bench: Option<BenchRun>,
    pub bench_offset: Option<f32>,
    pub error: Option<String>,
    pub quick: Quick,
    pub resident: Resident,
    /// 開著的編輯器（`nav.editor()` 是 `Some` 時才有）。
    pub editor: Option<crate::editor::Editor>,
    /// `--editor-state`：編輯器打開後要擺成哪個畫面再截圖。
    pub editor_shot: Option<crate::editor::Shot>,
    pub updater: crate::updater::Updater,
}

pub struct Startup {
    pub dir: PathBuf,
    pub store: Store,
    pub config_file: ConfigFile,
    pub binding: Binding,
    pub other_instance: bool,
    pub start: Start,
}

impl App {
    pub fn new(ctx: egui::Context, args: &Args, start: Startup) -> Result<App, String> {
        let cat = Catalog::open(&start.dir)?;
        let (config, config_warning) = start.config_file.load();
        let headless = args.headless();
        let sync_arrived = Arc::new(AtomicBool::new(false));
        let server = if headless || start.other_instance {
            Server::off()
        } else {
            Server::start(
                &start.dir,
                start.binding,
                meme_server::PORT,
                sync_wake(&ctx, &sync_arrived),
            )
        };
        let (ocr, ocr_lang) = start_ocr(&start.dir, headless);
        let mut app = App {
            thumbs: Thumbs::new(&ctx),
            ctx,
            dir: start.dir,
            store: start.store,
            cat,
            nav: Nav::default(),
            query: args.query.clone().unwrap_or_default(),
            filter: Filter::default(),
            order: Order::Added,
            all: Vec::new(),
            index: HashMap::new(),
            shown: Vec::new(),
            hits: HashMap::new(),
            shown_key: None,
            rev: 0,
            tags: Vec::new(),
            layout_key: (u64::MAX, 0, 0),
            layout: Layout::default(),
            detail: None,
            recent_used: Vec::new(),
            recent_added: Vec::new(),
            trash: Vec::new(),
            snack: None,
            copied: None,
            flash: HashMap::new(),
            job: None,
            queued_inputs: Vec::new(),
            near: VecDeque::new(),
            near_choice: NearChoice::ReplaceOld,
            near_same_for_rest: true,
            near_auto: None,
            report: None,
            dialog: None,
            cloud: CloudState {
                form: CloudForm::default(),
                test: None,
                sync: None,
                status: None,
                last_sync: None,
            },
            config,
            config_file: start.config_file,
            config_warning,
            forced_theme: args.theme,
            pairing: None,
            qr_hidden: false,
            server,
            sync_arrived,
            ocr,
            ocr_lang,
            ocr_counts: OcrCounts::default(),
            usage: Default::default(),
            devices: Vec::new(),
            pc_name_input: String::new(),
            selection: Selection::default(),
            batch_tags: None,
            batch_anchor: None,
            pending_collage: None,
            drag_hover: None,
            rebuild: None,
            demo: args.demo,
            headless,
            force_first_run: args.page == Some(PageArg::FirstRun),
            show_states: args.page == Some(PageArg::States),
            other_instance: start.other_instance,
            settings_query: String::new(),
            focus_search: false,
            scroll_to_top: false,
            head: -1,
            last_poll: Instant::now(),
            dirty: true,
            visible: Vec::new(),
            debug: Debug {
                actions: args.actions.iter().cloned().collect(),
                awaiting_drop: None,
                wait_until: None,
                point_at: None,
                idle_frames: 0,
                frames: 0,
                started: Instant::now(),
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
                screenshot: args.screenshot.clone(),
                dump_visible: args.dump_visible,
                timing: args.timing,
                bench: args.bench,
                quick: args.quick,
                notices: Vec::new(),
            },
            bench: None,
            bench_offset: None,
            error: None,
            quick: Quick::default(),
            resident: Resident::new(start.start, start.binding, headless),
            editor: None,
            editor_shot: args.editor_state,
            updater: crate::updater::Updater::new(if headless {
                Box::new(crate::updater::PrintLauncher)
            } else {
                Box::new(crate::updater::ShellLauncher)
            }),
        };
        app.cloud.form = form_from(app.config.cloud.as_ref());
        app.pc_name_input = app.pc_name();
        if headless {
            // 對話框、snackbar 的淡入在截圖時會被拍成半透明；截圖與量測一律不做動畫，拍到的就是停好的樣子。
            app.ctx.all_styles_mut(|s| s.animation_time = 0.0);
        }
        app.apply_theme();
        app.reload();
        app.purge_expired_trash();
        match args.page {
            Some(PageArg::Recent) => app.nav.set_recent_tab(RecentTab::Used),
            Some(PageArg::RecentAdded) => app.nav.set_recent_tab(RecentTab::Added),
            Some(PageArg::Trash) => app.nav.set_recent_tab(RecentTab::Trash),
            Some(PageArg::Settings) => app.nav.go(Section::Settings),
            Some(PageArg::Detail)
                if !args.actions.iter().any(|a| matches!(a, Action::Select(_))) =>
            {
                app.debug.actions.push_front(Action::Select(0));
            }
            Some(PageArg::Editor) => {
                if let Some(id) = crate::editor::start_id(&app) {
                    app.nav.open_editor(id);
                }
            }
            _ => {}
        }
        app.start_resident(args.quick, args.register_hotkey);
        Ok(app)
    }

    pub fn palette(&self) -> &'static crate::theme::Palette {
        crate::theme::palette(&self.ctx)
    }

    pub fn apply_theme(&self) {
        let pref = match (self.forced_theme, self.config.theme) {
            (Some(ForcedTheme::Light), _) | (None, ThemeChoice::Light) => {
                egui::ThemePreference::Light
            }
            (Some(ForcedTheme::Dark), _) | (None, ThemeChoice::Dark) => egui::ThemePreference::Dark,
            (None, ThemeChoice::System) => egui::ThemePreference::System,
        };
        self.ctx.set_theme(pref);
    }

    pub fn save_config(&mut self) {
        if let Err(e) = self.config_file.save(&self.config) {
            self.notify(format!("設定存不下來：{e}"));
        }
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.snack = Some(Snack {
            text: text.into(),
            action: None,
            at: Instant::now(),
        });
    }

    pub fn row_height(&self) -> f32 {
        self.config.thumb_size.row_height()
    }

    pub fn is_empty_library(&self) -> bool {
        self.all.is_empty() && self.trash.is_empty()
    }

    pub fn item(&self, id: MemeId) -> Option<&Item> {
        self.index.get(&id).map(|&i| &self.all[i])
    }

    // ---- 讀 ----

    /// 重讀清單（自己寫入之後、或別的行程寫了東西之後）。
    pub fn reload(&mut self) {
        let result = (|| -> Result<(), String> {
            self.all = self.cat.live(self.order)?;
            self.recent_used = self.cat.recently_used(RECENT_LIMIT)?;
            let mut added = self.all.clone();
            added.sort_by_key(|i| std::cmp::Reverse(i.facts.added_at));
            added.truncate(RECENT_LIMIT);
            self.recent_added = added;
            self.trash = self.cat.trash(&self.store)?;
            self.tags = tags::all(&self.store)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(t, n)| (t.as_str().to_string(), n))
                .collect();
            self.usage = self.cat.usage()?;
            self.devices = token::paired_devices(&self.store).map_err(|e| e.to_string())?;
            self.ocr_counts = self.store.ocr_counts().map_err(|e| e.to_string())?;
            let head = self.cat.head()?;
            if self.head >= 0 && head > self.head {
                let arrivals = self.cat.arrivals_since(self.head)?;
                if let Some((title, body)) = arrival_notice(&arrivals) {
                    self.system_notify(&title, &body);
                }
            }
            self.head = head;
            Ok(())
        })();
        if let Err(e) = result {
            self.error = Some(e);
        }
        self.index = self
            .all
            .iter()
            .enumerate()
            .map(|(i, it)| (it.id(), i))
            .collect();
        let index = &self.index;
        self.selection.retain(|id| index.contains_key(&id));
        if !self.selection.is_active() {
            self.batch_tags = None;
        }
        self.rev += 1;
        self.shown_key = None;
        self.refilter();
        self.refresh_detail();
        self.dirty = false;
    }

    /// 搜尋框或篩選變了才重算顯示的清單。
    pub fn refilter(&mut self) {
        let key = (
            self.query.clone(),
            self.filter.clone(),
            self.order,
            self.rev,
        );
        if self.shown_key.as_ref() == Some(&key) {
            return;
        }
        self.shown_key = Some(key);
        let mut q = Query::parse(&self.query);
        for t in &self.filter.tags {
            let term = Term::Tag(tags::fold(t));
            if !q.terms.contains(&term) {
                q.terms.push(term);
            }
        }
        self.hits.clear();
        let mut shown: Vec<usize> = if q.terms.is_empty() {
            (0..self.all.len()).collect()
        } else {
            match search::search(&self.store, &q, SEARCH_LIMIT) {
                Ok(hits) => hits
                    .into_iter()
                    .filter_map(|h| {
                        let i = *self.index.get(&h.id)?;
                        self.hits.insert(h.id, h.matches);
                        Some(i)
                    })
                    .collect(),
                Err(e) => {
                    self.error = Some(e.to_string());
                    Vec::new()
                }
            }
        };
        let f = &self.filter;
        shown.retain(|&i| {
            let it = &self.all[i];
            (!f.favorite || it.favorite)
                && (!f.gif || it.facts.kind == meme_core::model::MediaKind::Gif)
                && f.derived_of
                    .is_none_or(|d| it.facts.derived_from.as_ref().is_some_and(|x| x.from == d))
        });
        self.shown = shown;
        self.rev += 1;
        self.scroll_to_top = true;
    }

    /// 圖牆的排版，寬度或列高或清單變了才重算。
    pub fn layout_for(&mut self, width: f32) -> &Layout {
        let key = (self.rev, width.round() as u32, self.row_height() as u32);
        if key != self.layout_key {
            let aspects: Vec<f32> = self
                .shown
                .iter()
                .map(|&i| layout::clamp_aspect(self.all[i].facts.width, self.all[i].facts.height))
                .collect();
            self.layout = layout::justify(&aspects, width, self.row_height(), GAP);
            self.layout_key = key;
        }
        &self.layout
    }

    pub fn thumb_request(&self, item: &Item, big: bool) -> Request {
        let blob = self.store.blob_path(&item.facts.sha256, item.facts.kind);
        let thumb = self.store.thumb_path(&item.facts.sha256);
        Request {
            key: Key { id: item.id(), big },
            paths: if big {
                vec![blob, thumb]
            } else {
                vec![thumb, blob]
            },
        }
    }

    fn refresh_detail(&mut self) {
        let Some(id) = self.nav.selected() else {
            self.detail = None;
            return;
        };
        match self.store.meme(id) {
            Ok(Some(meme)) if meme.deleted_at.is_none() => {
                let derived = self.cat.derived_from(id).unwrap_or_default();
                match &mut self.detail {
                    Some(d) if d.id == id => {
                        d.meme = meme;
                        d.derived = derived;
                    }
                    _ => {
                        self.detail = Some(Detail {
                            id,
                            note: meme.note.clone(),
                            meme,
                            adding_tag: false,
                            tag_input: String::new(),
                            ocr_open: true,
                            derived,
                        });
                    }
                }
            }
            _ => {
                self.nav.replace_selection(id, None);
                self.detail = None;
            }
        }
    }

    // ---- 每一格 ----

    pub fn tick(&mut self) {
        self.drain_shell();
        self.update_tick();
        if self.thumbs.upload(&self.ctx) {
            self.ctx.request_repaint_after(Duration::from_millis(16));
        }
        for path in crate::dropfiles::take() {
            self.debug.awaiting_drop = None;
            self.queued_inputs.push(Input::Dropped(path));
        }
        if !self.headless {
            self.drag_hover = crate::dropfiles::hover();
        }
        self.poll_job();
        if self.sync_arrived.swap(false, Ordering::SeqCst) {
            // 手機先推 AddMeme 再補原圖：剛推來時縮圖與原圖都還沒到，那格記成讀不到，原圖到了要再讀一次。
            self.thumbs.retry_failed();
            self.dirty = true;
        }
        if !self.queued_inputs.is_empty() && self.job.is_none() {
            let inputs = std::mem::take(&mut self.queued_inputs);
            self.start_job(inputs);
        }
        if self.nav.selected() != self.detail.as_ref().map(|d| d.id) {
            self.refresh_detail();
        }
        if self.dirty {
            self.reload();
        } else if self.last_poll.elapsed() >= POLL_EVERY {
            self.last_poll = Instant::now();
            if self.cat.head().is_ok_and(|h| h != self.head) {
                self.reload();
            } else {
                // 配對、移除、最後同步時間不寫日誌，head 不會變：設定頁開著時另外重讀名單。
                if self.nav.section() == Section::Settings
                    && let Ok(d) = token::paired_devices(&self.store)
                {
                    self.devices = d;
                }
                self.ocr_counts = self.store.ocr_counts().unwrap_or(self.ocr_counts);
                if self
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.meme.ocr == meme_core::model::OcrText::NotRun)
                {
                    self.refresh_detail();
                }
            }
            if self.ocr_counts.not_run > 0 || self.job.is_some() {
                self.ctx.request_repaint_after(POLL_EVERY);
            }
        }
        if self
            .snack
            .as_ref()
            .is_some_and(|s| s.at.elapsed() > SNACK_FOR)
        {
            self.snack = None;
        }
        self.flash.retain(|_, at| at.elapsed() < FLASH_FOR);
        self.poll_cloud();
        self.poll_rebuild();
        self.debug_tick();
    }

    fn poll_job(&mut self) {
        let Some(job) = &mut self.job else { return };
        let before = job.progress.added.len();
        let near = job.poll();
        let p = job.progress.clone();
        for id in &p.added[before..] {
            self.flash.insert(*id, Instant::now());
        }
        if p.added.len() != before {
            self.dirty = true;
        }
        for prompt in near {
            match self.near_auto {
                Some(choice) => self.apply_near(&prompt, choice),
                None => self.near.push_back(prompt),
            }
        }
        if p.finished {
            self.job = None;
            self.near_auto = None;
            if let Some(ocr) = &self.ocr {
                ocr.wake();
            }
            self.after_import(p);
        }
    }

    fn after_import(&mut self, p: Progress) {
        self.dirty = true;
        let single_paste = p.label == "剪貼簿" && p.total == 1;
        if !p.failed.is_empty() && !single_paste {
            self.report = Some(p);
            return;
        }
        if single_paste {
            match (p.added.first(), p.duplicates.first(), p.failed.first()) {
                (Some(_), _, _) => self.notify("收進來了"),
                (_, Some(id), _) => {
                    let id = *id;
                    self.notify("這張已經在庫裡了");
                    self.nav.go(Section::Wall);
                    self.nav.select(id);
                }
                (_, _, Some(f)) => self.notify(f.reason.clone()),
                _ => {}
            }
            return;
        }
        let mut text = format!("新增 {} 張", p.added.len());
        if !p.duplicates.is_empty() {
            text.push_str(&format!("，{} 張已經在庫裡", p.duplicates.len()));
        }
        if p.stopped {
            text.push_str("（已停止）");
        }
        self.notify(text);
    }

    // ---- 動作（按鈕、快捷鍵、`--do` 都走這裡） ----

    pub fn start_job(&mut self, inputs: Vec<Input>) {
        if inputs.is_empty() {
            return;
        }
        if self.job.is_some() {
            self.queued_inputs.extend(inputs);
            return;
        }
        self.report = None;
        self.nav.go(Section::Wall);
        self.query.clear();
        self.filter = Filter::default();
        let ctx = self.ctx.clone();
        self.job = Some(import::start(self.dir.clone(), inputs, move || {
            ctx.request_repaint()
        }));
    }

    pub fn stop_job(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
        }
        self.near.clear();
    }

    pub fn paste_from_clipboard(&mut self) {
        match crate::clip::read_image() {
            Ok(bytes) => self.start_job(vec![Input::Bytes { bytes, url: None }]),
            Err(e) => self.notify(e),
        }
    }

    pub fn import_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("選一個放梗圖的資料夾")
            .pick_folder()
        {
            self.start_job(vec![Input::Folder(dir)]);
        }
    }

    pub fn answer_near(&mut self) {
        let Some(prompt) = self.near.pop_front() else {
            return;
        };
        let choice = self.near_choice;
        self.apply_near(&prompt, choice);
        if self.near_same_for_rest {
            self.near_auto = Some(choice);
            for p in std::mem::take(&mut self.near) {
                self.apply_near(&p, choice);
            }
        }
    }

    fn apply_near(&mut self, prompt: &NearPrompt, choice: NearChoice) {
        if let Err(e) = import::resolve_near(&mut self.store, prompt, choice) {
            self.notify(e);
        }
        self.dirty = true;
    }

    pub fn copy(&mut self, id: MemeId) {
        match crate::clip::copy_meme(
            &mut self.store,
            id,
            self.resident.sink,
            self.config.attach_file,
        ) {
            Ok(crate::clip::Copied { title, .. }) => {
                self.copied = Some((id, Instant::now()));
                self.notify(format!("已複製「{title}」，到聊天視窗按 Ctrl+V 貼上"));
                self.dirty = true;
            }
            Err(e) => self.notify(e),
        }
    }

    fn record(&mut self, op: Op) -> bool {
        match self.store.record(op, Time::now()) {
            Ok(_) => {
                self.dirty = true;
                true
            }
            Err(e) => {
                self.notify(format!("存不進去：{e}"));
                false
            }
        }
    }

    pub fn toggle_favorite(&mut self, id: MemeId) {
        let on = !self.item(id).is_some_and(|i| i.favorite);
        if self.record(Op::SetFavorite { id, on }) {
            self.notify(if on {
                "已加進收藏"
            } else {
                "已從收藏拿掉"
            });
        }
    }

    /// 刪除：進回收區（不問，給「復原」）。
    pub fn delete(&mut self, id: MemeId) {
        let pos = self.shown.iter().position(|&i| self.all[i].id() == id);
        let next = pos.and_then(|p| {
            self.shown
                .get(p + 1)
                .or_else(|| p.checked_sub(1).and_then(|q| self.shown.get(q)))
                .map(|&i| self.all[i].id())
        });
        if self.record(Op::Delete { id }) {
            self.nav.replace_selection(id, next);
            self.snack = Some(Snack {
                text: format!("已移到回收區，{}內都能還原", self.config.trash_days.label()),
                action: Some(SnackAction::UndoDelete(id)),
                at: Instant::now(),
            });
        }
    }

    pub fn restore(&mut self, id: MemeId) {
        if self.record(Op::Restore { id }) {
            self.notify("還原了");
        }
    }

    pub fn restore_all(&mut self) {
        let ids: Vec<MemeId> = self.trash.iter().map(Item::id).collect();
        let n = ids.len();
        for id in ids {
            if !self.record(Op::Restore { id }) {
                return;
            }
        }
        self.notify(format!("還原了 {n} 張"));
    }

    pub fn empty_trash(&mut self) {
        let trash = self.trash.clone();
        match self.cat.purge(&self.store, &trash) {
            Ok(_) => {
                for it in &trash {
                    self.thumbs.forget(it.id());
                }
                self.notify(format!("永久刪除了 {} 張", trash.len()));
            }
            Err(e) => self.notify(e),
        }
        self.dirty = true;
    }

    pub fn add_tag(&mut self, id: MemeId, name: &str) {
        let name = name.trim().trim_start_matches(['#', '＃']);
        if name.is_empty() {
            return;
        }
        match tags::add(&mut self.store, id, name, Time::now()) {
            Ok(_) => self.dirty = true,
            Err(e) => self.notify(e.to_string()),
        }
    }

    pub fn remove_tag(&mut self, id: MemeId, name: &str) {
        match tags::remove(&mut self.store, id, name, Time::now()) {
            Ok(_) => self.dirty = true,
            Err(e) => self.notify(e.to_string()),
        }
    }

    /// 備註跟庫裡的不一樣才寫。
    pub fn save_note(&mut self, id: MemeId, note: &str) {
        let current = self.store.meme(id).ok().flatten().map(|m| m.note);
        if current.as_deref() == Some(note) {
            return;
        }
        self.record(Op::SetNote {
            id,
            note: note.to_string(),
        });
    }

    /// 修正「圖裡的字」。OCR 不同步，只改這台的；行數沒變就沿用原本每行的位置（去字的「自動找字」還用得到），
    /// 變了就整張當一行。清空等於「這張沒有字」。
    pub fn set_ocr_text(&mut self, id: MemeId, text: &str) {
        use meme_core::model::{OcrLine, OcrRect, OcrText};
        let old: Vec<OcrRect> = match self.store.meme(id).ok().flatten().map(|m| m.ocr) {
            Some(OcrText::Text(lines)) => lines.iter().map(|l| l.rect).collect(),
            _ => Vec::new(),
        };
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let whole = OcrRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let ocr = OcrText::from_lines(
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| OcrLine {
                    text: (*l).to_string(),
                    rect: if old.len() == lines.len() {
                        old[i]
                    } else {
                        whole
                    },
                })
                .collect(),
        );
        match self.store.set_ocr(id, &ocr) {
            Ok(()) => {
                self.dirty = true;
                self.notify("圖裡的字改好了，搜尋會照新的字找");
            }
            Err(e) => self.notify(format!("存不進去：{e}")),
        }
    }

    // ---- 多選（桌面-03） ----

    /// 圖牆上點一張：Ctrl＋點加減、Shift＋點選一段；多選中直接點也是加減。不是多選就開詳細面板。
    pub fn click_tile(&mut self, id: MemeId, ctrl: bool, shift: bool) {
        if shift {
            let order: Vec<MemeId> = self.shown.iter().map(|&i| self.all[i].id()).collect();
            if !self.selection.is_active()
                && let Some(open) = self.nav.selected()
            {
                self.selection.toggle(open);
            }
            self.selection.extend_to(id, &order);
        } else if ctrl || self.selection.is_active() {
            if !self.selection.is_active()
                && let Some(open) = self.nav.selected().filter(|o| *o != id)
            {
                self.selection.toggle(open);
            }
            self.selection.toggle(id);
        } else {
            self.nav.select(id);
            return;
        }
        self.batch_tags = None;
        if self.selection.is_active() {
            self.nav.back();
        }
    }

    pub fn select_all(&mut self) {
        let order: Vec<MemeId> = self.shown.iter().map(|&i| self.all[i].id()).collect();
        self.selection.select_all(&order);
        self.nav.back();
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.batch_tags = None;
    }

    fn selected_tags(&self) -> Vec<(MemeId, Vec<String>)> {
        self.selection
            .ids()
            .iter()
            .map(|&id| {
                let tags = self
                    .store
                    .meme(id)
                    .ok()
                    .flatten()
                    .map(|m| m.tags.iter().map(|t| t.as_str().to_string()).collect())
                    .unwrap_or_default();
                (id, tags)
            })
            .collect()
    }

    /// 打開「給 N 張加標籤」。
    pub fn open_batch_tags(&mut self) {
        let memes = self.selected_tags();
        let lists: Vec<Vec<String>> = memes.into_iter().map(|(_, t)| t).collect();
        let common: Vec<String> = self.tags.iter().map(|(t, _)| t.clone()).collect();
        self.batch_tags = Some(BatchTags::new(&lists, &common, 5));
    }

    /// 套用：每張每個標籤各寫一筆 `TagAdd`／`TagRemove`。
    pub fn apply_batch_tags(&mut self) {
        let Some(mut b) = self.batch_tags.take() else {
            return;
        };
        b.add_typed();
        let plan = b.plan(&self.selected_tags());
        let now = Time::now();
        let (mut added, mut removed) = (0, 0);
        for e in &plan {
            let r = if e.add {
                tags::add(&mut self.store, e.id, &e.name, now).map(|_| added += 1)
            } else {
                tags::remove(&mut self.store, e.id, &e.name, now).map(|_| removed += 1)
            };
            if let Err(err) = r {
                self.notify(format!("標籤存不進去：{err}"));
                self.dirty = true;
                return;
            }
        }
        self.dirty = true;
        let n = self.selection.len();
        self.notify(match (added, removed) {
            (0, 0) => "標籤沒有變".to_string(),
            (a, 0) => format!("{n} 張圖加了 {a} 個標籤"),
            (0, r) => format!("{n} 張圖拿掉了 {r} 個標籤"),
            (a, r) => format!("{n} 張圖加了 {a} 個、拿掉 {r} 個標籤"),
        });
    }

    /// 全部都收藏了就全部拿掉，不然把還沒收藏的加進去。
    pub fn favorite_selection(&mut self) {
        let ids = self.selection.ids().to_vec();
        let all_on = ids
            .iter()
            .all(|id| self.item(*id).is_some_and(|i| i.favorite));
        let mut n = 0;
        for id in ids {
            if self.item(id).is_some_and(|i| i.favorite) == !all_on {
                continue;
            }
            if !self.record(Op::SetFavorite { id, on: !all_on }) {
                return;
            }
            n += 1;
        }
        self.notify(if all_on {
            format!("{n} 張從收藏拿掉了")
        } else {
            format!("{n} 張加進收藏")
        });
    }

    /// 一張一筆 `Delete`，進回收區；snackbar 的「復原」一次還原這幾張。
    pub fn delete_selection(&mut self) {
        let ids = self.selection.ids().to_vec();
        let mut done = Vec::new();
        for id in ids {
            if !self.record(Op::Delete { id }) {
                break;
            }
            self.nav.replace_selection(id, None);
            done.push(id);
        }
        self.clear_selection();
        self.snack = Some(Snack {
            text: format!(
                "{} 張移到回收區，{}內都能還原",
                done.len(),
                self.config.trash_days.label()
            ),
            action: Some(SnackAction::UndoDeleteMany(done)),
            at: Instant::now(),
        });
    }

    pub fn restore_many(&mut self, ids: &[MemeId]) {
        for &id in ids {
            if !self.record(Op::Restore { id }) {
                return;
            }
        }
        self.notify(format!("還原了 {} 張", ids.len()));
    }

    /// 「拼成一張」：用選的前幾張開編輯器的拼圖。
    pub fn collage_selection(&mut self) {
        let ids = self.selection.ids().to_vec();
        let Some(&first) = ids.first() else { return };
        if ids.len() < 2 {
            self.notify("至少選 2 張才拼得起來");
            return;
        }
        self.pending_collage = Some(ids);
        self.clear_selection();
        self.open_editor(first);
    }

    /// 「匯出到資料夾」：每張原圖照標題命名複製過去（同名的加編號，不蓋掉資料夾裡原本的檔）。
    pub fn export_selection(&mut self) {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("匯出到哪個資料夾")
            .pick_folder()
        else {
            return;
        };
        let ids = self.selection.ids().to_vec();
        match crate::clip::export(&self.store, &ids, &dir) {
            Ok(n) => self.notify(format!("匯出了 {n} 張到 {}", dir.display())),
            Err(e) => self.notify(e),
        }
    }

    // ---- 回收區 ----

    /// 回收區放滿設定的天數的：清掉原圖與縮圖（紀錄留著當墳碑，跟「清空回收區」同一件事）。
    pub fn purge_expired_trash(&mut self) {
        let now = Time::now();
        let keep = self.config.trash_days.days();
        let expired: Vec<Item> = self
            .trash
            .iter()
            .filter(|i| i.expired(now, keep))
            .cloned()
            .collect();
        if expired.is_empty() {
            return;
        }
        match self.cat.purge(&self.store, &expired) {
            Ok(_) => {
                for it in &expired {
                    self.thumbs.forget(it.id());
                }
                self.dirty = true;
            }
            Err(e) => self.notify(e),
        }
    }

    /// 重建縮圖：刪掉縮圖檔再請 meme-core 照原圖重做，畫面上的紋理丟掉重讀。
    pub fn rebuild_thumbs(&mut self) {
        let items = self.all.clone();
        let store_dir = self.dir.clone();
        self.notify(format!("正在重建 {} 張縮圖…", items.len()));
        self.rebuild = Some(Task::spawn(&self.ctx, move || {
            crate::services::rebuild_thumbs(&store_dir, &items)
        }));
    }

    fn poll_rebuild(&mut self) {
        if let Some(r) = self.rebuild.as_ref().and_then(Task::poll) {
            self.rebuild = None;
            self.thumbs.clear();
            match r {
                Ok(n) => self.notify(format!("重建了 {n} 張縮圖")),
                Err(e) => self.notify(e),
            }
        }
    }

    // ---- 配對管理 ----

    /// 移除一台手機：權杖立刻作廢（它下一個請求就被拒），要再同步得重新配對。
    pub fn unpair_device(&mut self, device: &PairedDevice) {
        match token::unpair(&mut self.store, &device.id) {
            Ok(Some(d)) => {
                self.devices.retain(|x| x.id != d.id);
                self.notify(format!(
                    "已移除「{}」；它要重新配對才能再同步",
                    device_label(&d.name)
                ));
            }
            Ok(None) => {
                self.devices.retain(|x| x.id != device.id);
                self.notify("這台已經不在配對名單上了");
            }
            Err(e) => self.notify(format!("移除不了：{e}")),
        }
        self.dirty = true;
    }

    /// 「電腦名稱」按儲存：寫進庫（手機找電腦、輸入配對碼時看到的名字），QR 換一張帶新名字的。
    pub fn save_pc_name(&mut self) {
        let wanted = self.pc_name_input.trim().to_string();
        match self.store.set_display_name(&wanted) {
            Ok(()) => {
                self.pc_name_input = self.pc_name();
                self.pairing = None;
                self.notify(format!("電腦名稱改成「{}」", self.pc_name_input));
            }
            Err(e) => self.notify(format!("存不進去：{e}")),
        }
    }

    /// 詳細面板的「編輯」：M9 的編輯器接到這裡（目前開一個占位畫面）。
    pub fn open_editor(&mut self, id: MemeId) {
        self.nav.open_editor(id);
    }

    pub fn reveal(&mut self, id: MemeId) {
        let Some(item) = self.item(id) else { return };
        let path = self.store.blob_path(&item.facts.sha256, item.facts.kind);
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path.as_os_str());
        if let Err(e) = std::process::Command::new("explorer.exe").arg(arg).spawn() {
            self.notify(format!("打不開檔案總管：{e}"));
        }
    }

    pub fn open_library_folder(&mut self) {
        if let Err(e) = std::process::Command::new("explorer.exe")
            .arg(&self.dir)
            .spawn()
        {
            self.notify(format!("打不開檔案總管：{e}"));
        }
    }

    pub fn open_language_settings(&mut self) {
        if let Err(e) = std::process::Command::new("explorer.exe")
            .arg("ms-settings:regionlanguage")
            .spawn()
        {
            self.notify(format!("打不開 Windows 設定：{e}"));
        }
    }

    pub fn share_link(&mut self, id: MemeId) {
        let (Some(cloud), Some(item)) = (self.config.cloud.clone(), self.item(id)) else {
            return;
        };
        match crate::services::share_url(&cloud, &item.facts.sha256) {
            Ok(url) => {
                self.ctx.copy_text(url);
                self.notify("已複製分享連結，7 天內有效（要先推送到雲端才看得到圖）");
            }
            Err(e) => self.notify(format!("做不出分享連結：{e}")),
        }
    }

    pub fn rerun_ocr(&mut self) {
        let ids: Vec<MemeId> = self.all.iter().map(Item::id).collect();
        for id in ids {
            if let Err(e) = self.store.set_ocr(id, &meme_core::model::OcrText::NotRun) {
                self.notify(e.to_string());
                return;
            }
        }
        if let Some(ocr) = &self.ocr {
            ocr.wake();
        }
        self.dirty = true;
        self.notify("已排進背景重新辨識");
    }

    /// 換一個庫：選的資料夾不是庫就在那裡建一個新的，然後記進 settings.json。
    pub fn change_library(&mut self) {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("梗圖庫要放在哪個資料夾")
            .pick_folder()
        else {
            return;
        };
        let opened = Store::init(&dir)
            .map_err(|e| e.to_string())
            .and_then(|s| Ok((s, Catalog::open(&dir)?)));
        match opened {
            Ok((store, cat)) => {
                if let Some(path) =
                    meme_core::settings::default_settings_path().filter(|_| !self.headless)
                {
                    let s = meme_core::settings::Settings {
                        library: dir.clone(),
                    };
                    if let Err(e) = s.save(&path) {
                        self.notify(format!("記不下新的位置：{e}"));
                    }
                }
                self.store = store;
                self.cat = cat;
                self.dir = dir;
                self.thumbs.clear();
                self.nav = Nav::default();
                self.clear_selection();
                self.pairing = None;
                self.head = -1;
                self.pc_name_input = self.pc_name();
                self.dirty = true;
                self.notify("換好了；同步伺服器與文字辨識要重開程式才會改用新的庫");
            }
            Err(e) => self.notify(format!("開不了那個資料夾：{e}")),
        }
    }

    // ---- 配對與雲端 ----

    /// 手機看到的電腦名稱（`/status`、配對回應、QR 都是這個）。`--demo` 沒改過名字時用假名，截圖不帶這台的真名。
    pub fn pc_name(&self) -> String {
        let name = self
            .store
            .display_name()
            .unwrap_or_else(|_| "這台電腦".into());
        let real = std::env::var("COMPUTERNAME").ok();
        if self.demo && real.as_deref() == Some(name.as_str()) {
            return "我的電腦".into();
        }
        name
    }

    /// 手機要連的位址：伺服器實際綁到的；伺服器沒開時照預設規則挑區網位址（截圖用假位址）。
    pub fn pairing_addrs(&self) -> Vec<SocketAddr> {
        if self.demo {
            return vec![SocketAddr::from(([192, 168, 25, 4], meme_server::PORT))];
        }
        match &self.server.state {
            ServerState::Running(addrs) => addrs
                .iter()
                .copied()
                .filter(|a| !a.ip().is_loopback())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// 發一組新的 PIN（5 分鐘）與 QR（10 分鐘）；兩個各自兌換，PIN 過期時一起換新。
    pub fn refresh_pairing(&mut self) {
        let now = Time::now();
        let pin = match token::new_pin(&mut self.store, now) {
            Ok(p) => p,
            Err(e) => {
                self.pairing = None;
                self.notify(format!("發不出配對碼：{e}"));
                return;
            }
        };
        let addrs = self.pairing_addrs();
        let cloud = self.config.cloud.clone();
        let has_secret = cloud.is_some();
        let pc_name = self.pc_name();
        let (qr, error) = match meme_core::pairing::issue_payload(
            &mut self.store,
            &pc_name,
            addrs.clone(),
            cloud,
            meme_core::pairing::QR_TTL,
        ) {
            Ok(payload) => match crate::qr::image(&payload.encode(), 1) {
                Ok(img) => (
                    Some(
                        self.ctx
                            .load_texture("pairing-qr", img, TextureOptions::NEAREST),
                    ),
                    None,
                ),
                Err(e) => (None, Some(e)),
            },
            Err(e) => (None, Some(e.to_string())),
        };
        self.pairing = Some(Pairing {
            pin: pin.0,
            expires: pin.1,
            qr,
            has_secret,
            addrs,
            error,
        });
    }

    pub fn ensure_pairing(&mut self) {
        let expired = self
            .pairing
            .as_ref()
            .is_none_or(|p| Time::now().0 >= p.expires.0);
        if expired {
            self.refresh_pairing();
        }
    }

    pub fn cloud_config_from_form(&self) -> Result<meme_core::cloud::CloudConfig, String> {
        let f = &self.cloud.form;
        let missing: Vec<&str> = [
            ("Endpoint", &f.endpoint),
            ("Bucket", &f.bucket),
            ("Access key", &f.access_key),
            ("Secret", &f.secret),
        ]
        .iter()
        .filter(|(_, v)| v.trim().is_empty())
        .map(|(n, _)| *n)
        .collect();
        if !missing.is_empty() {
            return Err(format!("還沒填：{}", missing.join("、")));
        }
        Ok(meme_core::cloud::CloudConfig {
            endpoint: f.endpoint.trim().trim_end_matches('/').to_string(),
            bucket: f.bucket.trim().to_string(),
            region: if f.region.trim().is_empty() {
                "auto".into()
            } else {
                f.region.trim().to_string()
            },
            access_key: f.access_key.trim().to_string(),
            secret: meme_core::cloud::Secret::new(f.secret.trim()),
            addressing: if f.virtual_host {
                meme_core::cloud::Addressing::VirtualHost
            } else {
                meme_core::cloud::Addressing::Path
            },
        })
    }

    pub fn save_cloud(&mut self) {
        match self.cloud_config_from_form() {
            Ok(c) => {
                self.config.cloud = Some(c);
                self.save_config();
                self.pairing = None;
                self.cloud.status = Some(Ok("存好了；QR 碼會帶上這組雲端設定".into()));
            }
            Err(e) => self.cloud.status = Some(Err(e)),
        }
    }

    pub fn clear_cloud(&mut self) {
        self.config.cloud = None;
        self.cloud.form = CloudForm::default();
        self.save_config();
        self.pairing = None;
        self.cloud.status = Some(Ok("已關掉雲端；之後只走 VPN 同步".into()));
    }

    pub fn test_cloud(&mut self) {
        match self.cloud_config_from_form() {
            Ok(c) => {
                self.cloud.status = None;
                self.cloud.test = Some(Task::spawn(&self.ctx, move || {
                    crate::services::cloud_test(&c)
                }));
            }
            Err(e) => self.cloud.status = Some(Err(e)),
        }
    }

    pub fn sync_cloud_now(&mut self) {
        let Some(c) = self.config.cloud.clone() else {
            self.cloud.status = Some(Err("先填好並儲存雲端設定".into()));
            return;
        };
        if self.cloud.sync.is_some() {
            return;
        }
        let dir = self.dir.clone();
        self.cloud.last_sync = Some(Instant::now());
        self.cloud.sync = Some(Task::spawn(&self.ctx, move || {
            crate::services::cloud_sync(&dir, &c)
        }));
    }

    fn poll_cloud(&mut self) {
        if let Some(r) = self.cloud.test.as_ref().and_then(Task::poll) {
            self.cloud.test = None;
            self.cloud.status = Some(r.map(|()| "連得上，金鑰也對".into()));
        }
        if let Some(r) = self.cloud.sync.as_ref().and_then(Task::poll) {
            self.cloud.sync = None;
            self.cloud.status = Some(r);
            self.dirty = true;
        }
        let due = self
            .cloud
            .last_sync
            .is_none_or(|t| t.elapsed() >= CLOUD_EVERY);
        if !self.headless
            && !self.resident.sync_paused
            && self.config.cloud.is_some()
            && due
            && self.cloud.sync.is_none()
        {
            self.sync_cloud_now();
        }
    }

    // ---- 截圖、量測、`--do` ----

    fn debug_tick(&mut self) {
        let d = &mut self.debug;
        d.frames += 1;
        if d.done.load(Ordering::Relaxed) {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.headless {
            return;
        }
        self.ctx.request_repaint();
        if let Some(at) = d.awaiting_drop {
            if at.elapsed() < Duration::from_secs(5) {
                return;
            }
            d.awaiting_drop = None;
        }
        if let Some(at) = d.wait_until {
            if Instant::now() < at {
                d.idle_frames = 0;
                return;
            }
            d.wait_until = None;
        }
        if self.job.is_some() || !self.queued_inputs.is_empty() {
            self.debug.idle_frames = 0;
            return;
        }
        let quick_never_opened = self.quick.opened_at.is_none();
        if self.debug.actions.front().is_some_and(Action::is_quick) && quick_never_opened {
            return;
        }
        if let Some(action) = self.debug.actions.pop_front() {
            self.debug.idle_frames = 0;
            self.run_action(action);
            return;
        }
        if self.dirty {
            return;
        }
        self.debug.idle_frames += 1;
        let quick_over = self.debug.quick
            && self.debug.screenshot.is_none()
            && self.resident.bench.is_none()
            && !quick_never_opened
            && (!self.quick.is_open() || self.debug.idle_frames > 30);
        if quick_over {
            self.finish_headless();
        }
    }

    /// 截圖、量測做完了：下一格關掉程式。
    pub fn finish_headless(&mut self) {
        self.debug.requested = true;
        self.debug.done.store(true, Ordering::Relaxed);
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// 清單變一次加一；快速面板拿它決定要不要重算結果。
    pub fn revision(&self) -> u64 {
        self.rev
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn reload_if_dirty(&mut self) {
        if self.dirty {
            self.reload();
        }
    }

    /// 結束前把背景的東西收乾淨：系統匣與快捷鍵、匯入、文字辨識、同步伺服器。
    pub fn shutdown(&mut self) {
        self.stop_resident();
        self.stop_job();
        drop(self.ocr.take());
        self.server.stop();
    }

    /// 畫完一格之後：畫面穩定了就拍照、印清單或開始量測。
    pub fn after_frame(&mut self, thumbs_busy: bool) {
        if !self.headless
            || self.debug.quick
            || self.debug.requested
            || self.debug.done.load(Ordering::Relaxed)
        {
            return;
        }
        if self.debug.timing
            && self.debug.screenshot.is_none()
            && !self.debug.dump_visible
            && self.debug.bench.is_none()
        {
            self.debug.requested = true;
            println!(
                "first_frame_ms={:.0}",
                self.debug.started.elapsed().as_secs_f64() * 1000.0
            );
            self.debug.done.store(true, Ordering::Relaxed);
            return;
        }
        if thumbs_busy {
            self.debug.idle_frames = 0;
        }
        let settled = self.debug.idle_frames >= 4 && self.debug.actions.is_empty();
        let gave_up = self.debug.started.elapsed() > SCREENSHOT_MAX_WAIT;
        if !(settled || gave_up) {
            return;
        }
        if self.debug.bench.is_some() {
            self.bench_frame();
            return;
        }
        self.debug.requested = true;
        if self.debug.dump_visible {
            for id in &self.visible {
                println!("{id}");
            }
        }
        if let Some(path) = self.debug.screenshot.clone() {
            let (done, ctx) = (self.debug.done.clone(), self.ctx.clone());
            let timing = self.debug.timing.then_some(self.debug.started);
            self.ctx.request_screenshot(move |img| {
                if let Some(started) = timing {
                    println!(
                        "first_frame_ms={:.0}",
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                }
                save_screenshot(&path, &img);
                done.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            });
        } else {
            self.debug.done.store(true, Ordering::Relaxed);
        }
    }

    /// `--bench scroll`：10 秒內從頂捲到底（到底就折返），記每一格的時間與紋理峰值。
    fn bench_frame(&mut self) {
        let now = Instant::now();
        let max_scroll = (self.layout.height - 400.0).max(0.0);
        let run = self.bench.get_or_insert_with(|| BenchRun {
            started: now,
            last: now,
            frames: Vec::new(),
            max_scroll,
            tiles: 0,
            upload_frames: Vec::new(),
            last_uploads: self.thumbs.uploads,
        });
        run.tiles += self.visible.len();
        let dt = now.duration_since(run.last).as_secs_f32() * 1000.0;
        run.last = now;
        if now > run.started {
            run.frames.push(dt);
            if self.thumbs.uploads > run.last_uploads {
                run.upload_frames.push(dt);
            }
        }
        run.last_uploads = self.thumbs.uploads;
        let t = now.duration_since(run.started).as_secs_f32() / BENCH_FOR.as_secs_f32();
        let phase = t.fract();
        let forward = (t as u32).is_multiple_of(2);
        let pos = if forward { phase } else { 1.0 - phase };
        self.bench_offset = Some(pos * run.max_scroll);
        if now.duration_since(run.started) >= BENCH_FOR {
            let frames = &run.frames;
            let over = frames.iter().filter(|&&f| f > 33.0).count();
            let mut sorted = frames.clone();
            sorted.sort_by(f32::total_cmp);
            let pct = |v: &[f32], q: f32| {
                v.get(((v.len() as f32 - 1.0) * q) as usize)
                    .copied()
                    .unwrap_or(0.0)
            };
            let mut up = run.upload_frames.clone();
            up.sort_by(f32::total_cmp);
            println!(
                "bench=scroll items={} wall_height_px={:.0} frames={} frames_over_33ms={} ratio={:.2}% frame_ms_p50={:.1} p95={:.1} max={:.1} tiles_per_frame={:.1} uploads={} upload_frames={} upload_frame_ms_p50={:.1} p95={:.1} texture_bytes_peak={} textures_loaded_end={}",
                self.shown.len(),
                self.layout.height,
                frames.len(),
                over,
                100.0 * over as f32 / frames.len().max(1) as f32,
                pct(&sorted, 0.5),
                pct(&sorted, 0.95),
                sorted.last().copied().unwrap_or(0.0),
                run.tiles as f32 / frames.len().max(1) as f32,
                self.thumbs.uploads,
                up.len(),
                pct(&up, 0.5),
                pct(&up, 0.95),
                self.thumbs.bytes_peak,
                self.thumbs.loaded(),
            );
            self.debug.requested = true;
            self.debug.done.store(true, Ordering::Relaxed);
        }
    }

    fn run_action(&mut self, action: Action) {
        let selected = self.nav.selected();
        match action {
            Action::Select(n) => {
                if let Some(&i) = self.shown.get(n) {
                    let id = self.all[i].id();
                    self.nav.select(id);
                    self.refresh_detail();
                }
            }
            Action::Tag(name) => {
                if let Some(id) = selected {
                    self.add_tag(id, &name);
                }
            }
            Action::Untag(name) => {
                if let Some(id) = selected {
                    self.remove_tag(id, &name);
                }
            }
            Action::Note(note) => {
                if let Some(id) = selected {
                    if let Some(d) = &mut self.detail {
                        d.note = note.clone();
                    }
                    self.save_note(id, &note);
                }
            }
            Action::Favorite => {
                if let Some(id) = selected {
                    self.toggle_favorite(id);
                }
            }
            Action::Delete => {
                if let Some(id) = selected {
                    self.delete(id);
                }
            }
            Action::Restore => {
                if let Some(id) = self.trash.first().map(Item::id) {
                    self.restore(id);
                }
            }
            Action::RestoreAll => self.restore_all(),
            Action::Paste(path) => match std::fs::read(&path) {
                Ok(bytes) => self.start_job(vec![Input::Bytes { bytes, url: None }]),
                Err(e) => {
                    println!("paste failed: {e}");
                    EXIT_CODE.store(1, Ordering::Relaxed);
                }
            },
            Action::Drop(paths) => {
                let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
                if crate::dropfiles::simulate(&refs) {
                    self.debug.awaiting_drop = Some(Instant::now());
                } else {
                    println!("drop failed: 沒有視窗代號");
                    EXIT_CODE.store(1, Ordering::Relaxed);
                }
            }
            Action::AskEmptyTrash => self.dialog = Some(Dialog::EmptyTrash(self.trash.len())),
            Action::QuickType(text) => {
                self.quick.query = text;
                crate::ui::quick::press(self, crate::quick::Input::QueryChanged);
            }
            Action::QuickKey(input) => crate::ui::quick::press(self, input),
            Action::Pick(n) | Action::PickRange(n) => {
                if let Some(&i) = self.shown.get(n) {
                    let id = self.all[i].id();
                    let range = matches!(action, Action::PickRange(_));
                    self.click_tile(id, !range, range);
                }
            }
            Action::BatchTags => self.open_batch_tags(),
            Action::BatchType(text) => {
                if let Some(b) = &mut self.batch_tags {
                    b.input = text;
                }
            }
            Action::BatchToggle(name) => {
                if let Some(b) = &mut self.batch_tags {
                    b.toggle(&name);
                }
            }
            Action::BatchApply => self.apply_batch_tags(),
            Action::BatchDelete => self.delete_selection(),
            Action::Hover(n) => {
                self.drag_hover = Some(crate::dropfiles::Hover {
                    count: n,
                    folders: false,
                });
            }
            Action::Unpair(n) => {
                if let Some(d) = self.devices.get(n).cloned() {
                    self.dialog = Some(Dialog::Unpair(d));
                }
            }
            Action::Confirm => match self.dialog.take() {
                Some(Dialog::Unpair(d)) => self.unpair_device(&d),
                Some(Dialog::EmptyTrash(_)) => self.empty_trash(),
                Some(Dialog::EditOcr(id, text)) => self.set_ocr_text(id, &text),
                None => {}
            },
            Action::PcName(name) => {
                self.pc_name_input = name;
                self.save_pc_name();
            }
            Action::TogglePause => self.toggle_pause(),
            Action::CheckUpdate => self.check_update_now(),
            Action::UpdateDownload => self.download_update(),
            Action::UpdateInstall => self.install_update(),
            Action::Copy(n) => {
                if let Some(&i) = self.shown.get(n) {
                    self.copy(self.all[i].id());
                }
            }
            Action::Point(n) => {
                self.debug.point_at = self.shown.get(n).map(|&i| self.all[i].id());
            }
            Action::Wait(ms) => {
                self.debug.wait_until = Some(Instant::now() + Duration::from_millis(ms));
            }
            Action::EditOcr => {
                if let Some(d) = &self.detail {
                    self.dialog = Some(Dialog::EditOcr(d.id, d.meme.ocr.plain()));
                }
            }
        }
        if self.dirty {
            self.reload();
        }
    }
}

/// 截圖存成 PNG，印一行 `screenshot=<路徑> <寬>x<高>`；存不下來時結束碼 1。
pub fn save_screenshot(path: &Path, img: &egui::ColorImage) {
    let [w, h] = img.size;
    match image::save_buffer(
        path,
        img.as_raw(),
        w as u32,
        h as u32,
        image::ColorType::Rgba8,
    ) {
        Ok(()) => println!("screenshot={} {w}x{h}", path.display()),
        Err(e) => {
            println!("screenshot failed: {e}");
            EXIT_CODE.store(1, Ordering::Relaxed);
        }
    }
}

/// 裝置名單上的稱呼：配對時沒報名字的叫「手機」。
pub fn device_label(name: &str) -> &str {
    if name.trim().is_empty() {
        "手機"
    } else {
        name
    }
}

/// 同步進新圖的通知：一輪合成一則；只有一台時寫它的名字，好幾台時寫合計。
pub fn arrival_notice(arrivals: &[crate::catalog::Arrival]) -> Option<(String, String)> {
    let total: u64 = arrivals.iter().map(|a| a.count).sum();
    if total == 0 {
        return None;
    }
    let title = match arrivals {
        [one] => format!("從 {} 收到 {total} 張新圖", device_label(&one.name)),
        _ => format!("從 {} 台裝置收到 {total} 張新圖", arrivals.len()),
    };
    let body = match arrivals {
        [_] => "打開梗圖庫，排在圖牆最前面".to_string(),
        many => many
            .iter()
            .map(|a| format!("{} {} 張", device_label(&a.name), a.count))
            .collect::<Vec<_>>()
            .join("、"),
    };
    Some((title, body))
}

/// 「最後同步」那一行：沒同步過、剛剛、N 分鐘前…一週以上寫日期。
pub fn last_sync_text(last: Option<Time>, now: Time) -> String {
    match last {
        None => "還沒同步過".into(),
        Some(t) if now.0 - t.0 >= 7 * 24 * 3600 * 1000 => {
            format!("{}同步", crate::ui::detail::date(t))
        }
        Some(t) => format!(
            "{}同步",
            crate::resident::ago(Duration::from_millis((now.0 - t.0).max(0) as u64))
        ),
    }
}

fn form_from(c: Option<&meme_core::cloud::CloudConfig>) -> CloudForm {
    match c {
        Some(c) => CloudForm {
            endpoint: c.endpoint.clone(),
            bucket: c.bucket.clone(),
            region: c.region.clone(),
            access_key: c.access_key.clone(),
            secret: c.secret.expose().to_string(),
            virtual_host: c.addressing == meme_core::cloud::Addressing::VirtualHost,
            show_secret: false,
        },
        None => CloudForm {
            region: "auto".into(),
            ..CloudForm::default()
        },
    }
}

#[cfg(windows)]
fn start_ocr(dir: &Path, headless: bool) -> (Option<OcrWorker>, Result<LanguageStatus, String>) {
    match meme_core::ocr::WinOcr::new() {
        Ok(engine) => {
            use meme_core::ocr::Ocr;
            let lang = engine.language();
            let worker = (!headless).then(|| OcrWorker::start(dir.to_path_buf(), Arc::new(engine)));
            (worker, Ok(lang))
        }
        Err(e) => (None, Err(e.to_string())),
    }
}

#[cfg(not(windows))]
fn start_ocr(_dir: &Path, _headless: bool) -> (Option<OcrWorker>, Result<LanguageStatus, String>) {
    (None, Err("這個平台沒有內建的文字辨識".into()))
}

/// 給同步伺服器的叫醒：記下「有新東西」並請畫面馬上畫一格，視窗閒著也會重讀。
pub fn sync_wake(ctx: &egui::Context, flag: &Arc<AtomicBool>) -> Arc<dyn Fn() + Send + Sync> {
    let ctx = ctx.clone();
    let flag = flag.clone();
    Arc::new(move || {
        flag.store(true, Ordering::SeqCst);
        ctx.request_repaint();
    })
}
