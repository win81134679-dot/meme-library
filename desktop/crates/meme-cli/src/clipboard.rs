//! 讀剪貼簿裡的圖。瀏覽器「複製圖片」同時放圖與 HTML 片段，HTML 裡的 `<img src>` 記成來源網址。

use meme_core::ingest;

pub struct ClipboardImage {
    /// PNG 或其他 `ingest::add` 認得的圖片位元組。
    pub bytes: Vec<u8>,
    pub url: Option<String>,
}

#[cfg(windows)]
pub fn read() -> Result<ClipboardImage, String> {
    use clipboard_win::formats::{CF_DIB, Html, RawData};
    use clipboard_win::{Clipboard, get, is_format_avail, register_format};

    let _open = Clipboard::new_attempts(10).map_err(|e| format!("打不開剪貼簿：{e}"))?;
    let png = register_format("PNG").filter(|f| is_format_avail(f.get()));
    let bytes = if let Some(format) = png {
        // 瀏覽器放的 PNG 保有透明度，DIB 版本通常已經被壓平。
        get::<Vec<u8>, _>(RawData(format.get())).map_err(|e| format!("讀剪貼簿的 PNG：{e}"))?
    } else if is_format_avail(CF_DIB) {
        let dib =
            get::<Vec<u8>, _>(RawData(CF_DIB)).map_err(|e| format!("讀剪貼簿的點陣圖：{e}"))?;
        ingest::dib_to_png(&dib).map_err(|e| e.to_string())?
    } else {
        return Err("剪貼簿裡沒有圖片（複製圖片本身；複製檔案請直接 meme add 那個檔）".into());
    };
    let url = Html::new()
        .filter(|f| is_format_avail(f.code()))
        .and_then(|f| get::<String, _>(f).ok())
        .and_then(|html| img_src(&html));
    Ok(ClipboardImage { bytes, url })
}

#[cfg(not(windows))]
pub fn read() -> Result<ClipboardImage, String> {
    let _ = ingest::dib_to_png;
    Err("剪貼簿匯入只支援 Windows".into())
}

/// 第一個 http／https 的 `<img src>`；`data:` 與 `file:` 不是網址，略過。
pub fn img_src(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<img") {
        let start = from + found + 4;
        from = start;
        if !html[start..].starts_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let end = lower[start..].find('>').map_or(html.len(), |n| start + n);
        if let Some(url) = attribute(&html[start..end], &lower[start..end], "src")
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            return Some(url.replace("&amp;", "&"));
        }
    }
    None
}

/// `tag` 與 `lower`（同一段的小寫）逐位元組對齊，屬性名用小寫找、值從原文取。
fn attribute<'a>(tag: &'a str, lower: &str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_ok =
            lower[..at].ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'');
        let rest = tag[from..].trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        if !before_ok {
            continue;
        }
        let value = value.trim_start();
        return match value.chars().next()? {
            q @ ('"' | '\'') => {
                let inner = &value[1..];
                inner.find(q).map(|n| &inner[..n])
            }
            _ => Some(value.split(|c: char| c.is_ascii_whitespace()).next()?),
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::img_src;

    #[test]
    fn finds_the_first_web_image() {
        let html = r#"<html><body><!--StartFragment--><img alt="x" SRC="https://i.example.com/a/b.jpg?w=1&amp;h=2" width=3><!--EndFragment--></body></html>"#;
        assert_eq!(
            img_src(html).as_deref(),
            Some("https://i.example.com/a/b.jpg?w=1&h=2")
        );
    }

    #[test]
    fn skips_data_urls_and_takes_the_next_real_one() {
        let html = "<img src='data:image/png;base64,AAAA'><IMG class=a src=http://x.test/y.gif>";
        assert_eq!(img_src(html).as_deref(), Some("http://x.test/y.gif"));
    }

    #[test]
    fn no_image_or_not_a_web_address_gives_none() {
        assert_eq!(img_src("<p>just text</p>"), None);
        assert_eq!(img_src(r#"<img src="file:///C:/a.png">"#), None);
        assert_eq!(img_src(r#"<imgx src="https://a.test/b.png">"#), None);
        assert_eq!(img_src(r#"<img data-src="https://a.test/b.png">"#), None);
        assert_eq!(img_src(""), None);
    }
}
