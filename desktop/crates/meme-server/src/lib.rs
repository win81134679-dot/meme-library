//! 同步伺服器（M5）：電腦端的 HTTP＋JSON，協定正本是 `docs\協定.md`。
//! 每個端點只是把 `meme_core::sync` 的主機函式接到路由上；用戶端（`meme sync`、測試）在 `client`。

pub mod bind;
pub mod client;
pub mod server;
pub mod throttle;

/// 跟 vdrop 的 45777 錯開。
pub const PORT: u16 = 45790;
