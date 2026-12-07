// release 版不開主控台視窗。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod args;
mod catalog;
mod clip;
mod clipboard_out;
mod config;
mod dropfiles;
mod editor;
mod hotkey;
mod icons;
mod import;
mod instance;
mod layout;
mod lru;
mod menu_icons;
mod nav;
mod panel_frame;
mod qr;
mod quick;
mod resident;
mod select;
mod services;
mod theme;
mod thumbs;
mod toast;
mod tray;
mod ui;
mod updater;
mod widgets;

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};

use eframe::egui;
use meme_core::settings::{self, Settings};
use meme_core::store::Store;

use crate::app::{App, EXIT_CODE, Startup};
use crate::args::Args;
use crate::config::ConfigFile;
use crate::instance::Claim;
use crate::resident::Start;
use crate::services::Binding;
use crate::tray::Request;

const APP_NAME: &str = "梗圖庫";
const ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon-64.png");

/// 主視窗與快速面板是兩個視窗、共用同一份 `App`：面板是 eframe 的 deferred viewport，
/// 主視窗藏在系統匣時它也自己重畫，所以 `App` 要能跨兩個畫面回呼借用（都在畫面執行緒，不會同時鎖）。
struct Shell {
    app: Arc<Mutex<App>>,
}

fn lock(app: &Mutex<App>) -> MutexGuard<'_, App> {
    app.lock().unwrap_or_else(|e| e.into_inner())
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut app = lock(&self.app);
        if ctx.input(|i| i.viewport().close_requested()) && app.close_to_tray() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        app.tick();
    }

    /// `--do point=<n>`：只在截圖時，對主視窗自己的輸入補一個游標位置，真的滑鼠不動。
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let app = lock(&self.app);
        if !app.headless || raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        if let Some(id) = app.debug.point_at
            && let Some(r) = ctx.read_response(egui::Id::unique(("tile", id)))
        {
            raw.events.push(egui::Event::PointerMoved(r.rect.center()));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let panel_exists = ctx.input(|i| i.raw.viewports.contains_key(&resident::panel_id()));
        {
            let mut app = lock(&self.app);
            app.resident_tick(panel_exists);
            if app.resident.main_visible || app.headless {
                ui.painter()
                    .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
                ui::draw(&mut app, ui);
                let panel_wants = app.resident.panel_wants.clone();
                if app.quick.is_open() {
                    app.thumbs.want(panel_wants);
                }
                app.thumbs.flush();
                let busy = app.thumbs.upload(&ctx);
                app.after_frame(busy);
            }
        }
        let shared = self.app.clone();
        ctx.show_viewport_deferred(
            resident::panel_id(),
            egui::ViewportBuilder::default()
                .with_title(resident::PANEL_TITLE)
                .with_inner_size(resident::PANEL_SIZE)
                .with_position([-20000.0, -20000.0])
                .with_decorations(false)
                .with_resizable(false)
                .with_taskbar(false)
                .with_window_level(egui::WindowLevel::AlwaysOnTop)
                .with_visible(false)
                .with_active(false)
                .with_drag_and_drop(false),
            move |ui, _class| ui::quick::frame(&mut lock(&shared), ui),
        );
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        lock(&self.app).shutdown();
    }
}

fn fail(msg: &str) -> ! {
    let _ = writeln!(std::io::stderr(), "{msg}");
    std::process::exit(2);
}

/// 庫在哪：`--library` ＞ `settings.json` ＞ 預設的 `Documents\梗圖庫\`（第一次用就建好並記下）。
/// 截圖、量測一定要給 `--library`，不碰使用者真的庫。
fn library(args: &Args) -> Result<PathBuf, String> {
    if let Some(dir) = &args.library {
        return Ok(dir.clone());
    }
    if args.headless() {
        return Err("截圖、量測要用 --library 指定庫".into());
    }
    let path = settings::default_settings_path().ok_or("找不到 %APPDATA%")?;
    if let Some(s) = Settings::load(&path).map_err(|e| e.to_string())? {
        return Ok(s.library);
    }
    let dir = settings::default_library_dir().ok_or("找不到「文件」資料夾")?;
    Settings {
        library: dir.clone(),
    }
    .save(&path)
    .map_err(|e| e.to_string())?;
    Ok(dir)
}

fn config_file(args: &Args) -> ConfigFile {
    match (&args.config, args.headless()) {
        (Some(dir), _) => ConfigFile::at(dir),
        (None, true) => ConfigFile::memory(),
        (None, false) => settings::default_settings_path()
            .and_then(|p| p.parent().map(ConfigFile::at))
            .unwrap_or_else(ConfigFile::memory),
    }
}

fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() {
    let args = match args::parse(std::env::args_os().skip(1)) {
        Ok(a) => a,
        Err(e) => fail(&e),
    };
    let headless = args.headless();
    let start = match (args.quick, args.tray) {
        (true, _) => Start::Quick,
        (false, true) => Start::Tray,
        _ => Start::Window,
    };
    let other_instance = !headless && {
        let request = match start {
            Start::Window => Some(Request::ShowMain),
            Start::Quick => Some(Request::Quick),
            Start::Tray => None,
        };
        match instance::claim(request) {
            Claim::First => false,
            Claim::Forwarded => std::process::exit(0),
            Claim::Orphaned => true,
        }
    };
    let dir = library(&args).unwrap_or_else(|e| fail(&e));
    let store =
        Store::init(&dir).unwrap_or_else(|e| fail(&format!("開不了梗圖庫 {}：{e}", dir.display())));
    let binding = if args.no_server {
        Binding::Off
    } else if args.local_only {
        Binding::LocalOnly
    } else {
        Binding::Lan
    };
    let size = args.size.unwrap_or([1180.0, 740.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size(size)
        .with_min_inner_size([680.0, 520.0])
        // winit 的 OLE 拖放在以系統管理員執行時收不到檔案總管拖來的檔，改由 dropfiles 收 WM_DROPFILES。
        .with_drag_and_drop(false);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    if headless {
        // eframe 畫完第一格一定會把視窗設成可見；放到螢幕外、不搶焦點、不上工作列，使用者看不到。
        viewport = viewport
            .with_position([-20000.0, -20000.0])
            .with_active(false)
            .with_taskbar(false);
    } else if start != Start::Window {
        // 系統匣、快速面板啟動：第一格放在螢幕外畫，畫完 `resident_tick` 就藏起來，要開主視窗時才移回中央。
        viewport = viewport
            .with_position([-20000.0, -20000.0])
            .with_active(false);
    }
    let centered = start == Start::Window && !headless;
    let options = eframe::NativeOptions {
        viewport,
        centered,
        ..Default::default()
    };
    let config = config_file(&args);
    let result = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            if !theme::install_fonts(&cc.egui_ctx) {
                let _ = writeln!(std::io::stderr(), "讀不到 msjh.ttc，中文會顯示成方塊");
            }
            dropfiles::install(cc);
            let startup = Startup {
                dir,
                store,
                config_file: config,
                binding,
                other_instance,
                start,
            };
            let app = App::new(cc.egui_ctx.clone(), &args, startup)?;
            Ok(Box::new(Shell {
                app: Arc::new(Mutex::new(app)),
            }))
        }),
    );
    if let Err(e) = result {
        fail(&format!("開不了視窗：{e}"));
    }
    std::process::exit(i32::from(EXIT_CODE.load(Ordering::Relaxed)));
}
