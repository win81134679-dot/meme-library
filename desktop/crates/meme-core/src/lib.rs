//! 梗圖庫的核心：資料形狀（`model`）、庫資料夾與 sqlite（`store`）、設定檔（`settings`）、
//! 收圖與去重（`ingest`、`dedup`）、找得到（`tags`、`ocr`、`search`）、雲端中繼與配對（`cloud`、`pairing`）、
//! 同步（`sync`）與配對權杖（`token`）、編輯文件（`edit`）與它的畫法（`render`、`gif_edit`）、
//! 自動更新的清單驗簽與下載（`update`）。

pub mod cloud;
pub mod dedup;
pub mod edit;
pub mod gif_edit;
pub mod ingest;
pub mod model;
pub mod ocr;
pub mod pairing;
pub mod render;
pub mod search;
pub mod settings;
pub mod store;
pub mod sync;
pub mod tags;
pub mod token;
pub mod update;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
