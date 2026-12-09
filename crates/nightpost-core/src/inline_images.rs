//! Pictures sent inside an email (`<img src="cid:…">`), for the reading pane.
//!
//! The synced copy of an email keeps its text and HTML but not the pictures
//! inside it, and a big email is synced without them (`slim_fetch`). So a
//! `cid:` picture needs the whole email from the server. The app's worker
//! fetches it ([`crate::engine::fetch_raw`]), [`pictures`] turns each part
//! the HTML refers to into a `data:` URL, and [`embed`] points the HTML at
//! them. The reading pane's Content Security Policy already allows `data:`
//! pictures, so the sandbox doesn't change.
//!
//! Everything here reads input from the sender: Content-IDs, the HTML and
//! the parts are all treated as hostile, and sizes are capped.

use crate::email_view::tag_end;
use crate::html_clean::{set_attr, tag_attr};
use anyhow::{anyhow, Result};
use std::collections::HashMap;

/// The biggest single picture embedded. A bigger one stays a broken
/// picture (it can still be opened as an attachment), so one email can't
/// fill the reading pane's memory.
pub const MAX_PICTURE: usize = 16 * 1024 * 1024;
/// The most picture bytes embedded from one email.
pub const MAX_TOTAL: usize = 48 * 1024 * 1024;

/// Content-ID → `data:` URL, keyed as [`key`] writes them.
pub type Pictures = HashMap<String, String>;

/// The Content-IDs the HTML's `<img src="cid:…">` pictures refer to, each
/// once, in order, keyed as [`key`] writes them. Empty when there are none,
/// so the email needn't be fetched.
pub fn referenced(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for_each_img(html, |tag| {
        if let Some(k) = cid_of(tag).filter(|k| !out.contains(k)) {
            out.push(k);
        }
        None
    });
    out
}

/// The pictures among `wanted` (from [`referenced`]) in a raw email, as
/// `data:` URLs. Parts that aren't pictures, or are too big, are left out.
/// Errs only if the email can't be read at all.
pub fn pictures(raw: &[u8], wanted: &[String]) -> Result<Pictures> {
    pictures_within(raw, wanted, MAX_PICTURE, MAX_TOTAL)
}

fn pictures_within(raw: &[u8], wanted: &[String], max_one: usize, max_total: usize) -> Result<Pictures> {
    use base64::Engine;
    use mail_parser::MimeHeaders;
    let msg = mail_parser::MessageParser::default().parse(raw).ok_or_else(|| anyhow!("couldn't read the email"))?;
    let mut out = Pictures::new();
    let mut total = 0;
    for part in &msg.parts {
        let Some(k) = part.content_id().map(key).filter(|k| wanted.contains(k) && !out.contains_key(k)) else { continue };
        let data = part.contents();
        if data.len() > max_one || total + data.len() > max_total {
            continue;
        }
        let declared = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")).to_ascii_lowercase());
        let Some(mime) = picture_type(data, declared.as_deref()) else { continue };
        total += data.len();
        out.insert(k, format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data)));
    }
    Ok(out)
}

/// The HTML with each `<img src="cid:…">` found in `pics` pointing at its
/// `data:` URL instead. Pictures not in `pics` are left as they were.
pub fn embed(html: &str, pics: &Pictures) -> String {
    if pics.is_empty() {
        return html.to_string();
    }
    for_each_img(html, |tag| {
        let url = pics.get(&cid_of(tag)?)?;
        Some(set_attr(tag, "src", Some(url)))
    })
}

/// A Content-ID as a lookup key: the `<>` and spaces around it gone,
/// `%`-escapes decoded (a `cid:` URL is escaped, the header isn't, as
/// RFC 2392 says) and lower case, since mail apps differ in case.
pub fn key(cid: &str) -> String {
    let bytes = cid.trim().trim_matches(['<', '>']).trim().as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_lowercase()
}

/// The key of an `<img>` tag's `cid:` picture, if it has one.
fn cid_of(tag: &str) -> Option<String> {
    let src = tag_attr(tag, "src")?.replace("&amp;", "&");
    let src = src.trim();
    // `get` rather than slicing: the fifth byte may sit inside a character.
    let rest = src.get(..4).filter(|p| p.eq_ignore_ascii_case("cid:")).and_then(|_| src.get(4..))?;
    Some(key(rest)).filter(|k| !k.is_empty())
}

/// Walk the `<img>` tags, replacing each one `f` returns a new tag for.
fn for_each_img(html: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(i) = lower.get(at..).and_then(|s| s.find("<img")).map(|i| at + i) {
        let end = tag_end(html, i);
        let tag = &html[i..end];
        out.push_str(&html[at..i]);
        out.push_str(&f(tag).unwrap_or_else(|| tag.to_string()));
        at = end;
    }
    out.push_str(&html[at..]);
    out
}

/// What kind of picture `data` is, by its first bytes, or by the part's
/// declared type when those aren't known. SVG is left out: it's a document
/// that can load other things, not just a picture.
fn picture_type(data: &[u8], declared: Option<&str>) -> Option<&'static str> {
    let sniffed = match data {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'B', b'M', ..] => Some("image/bmp"),
        // iPhone photos: an ISO media file whose brand says HEIF.
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', b'i', b'c' | b'x', ..] => Some("image/heic"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'm', b'i', b'f', b'1', ..] => Some("image/heif"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f', ..] => Some("image/avif"),
        _ => None,
    };
    sniffed.or_else(|| match declared? {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "image/tiff" => Some("image/tiff"),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];

    /// An email with a picture inside it, a part that isn't a picture, and
    /// a picture nothing refers to.
    fn raw() -> String {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(PNG);
        format!(
            "From: a@b.example\r\nSubject: x\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=B\r\n\r\n\
--B\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:Pic1@Mac\">\r\n\
--B\r\nContent-Type: image/png\r\nContent-ID: <pic1@mac>\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n\
--B\r\nContent-Type: text/html\r\nContent-ID: <page@mac>\r\n\r\n<script>x</script>\r\n\
--B\r\nContent-Type: image/png\r\nContent-ID: <unused@mac>\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--B--\r\n"
        )
    }

    #[test]
    fn finds_the_pictures_the_html_refers_to() {
        let html = r#"<img src="cid:Pic1@Mac"><img src='CID:pic1@mac'><img alt=x src=cid:a%20b@c><img src="https://x.example/a.png"><img src="cid:"><IMG SRC="cid:&lt;z&gt;">"#;
        assert_eq!(referenced(html), vec!["pic1@mac", "a b@c", "&lt;z&gt;"]);
        assert!(referenced("<p>No pictures</p><img src=\"data:image/png;base64,AA\">").is_empty());
    }

    #[test]
    fn turns_referenced_parts_into_data_urls() {
        let pics = pictures(raw().as_bytes(), &["pic1@mac".into(), "page@mac".into(), "missing@mac".into()]).unwrap();
        assert_eq!(pics.len(), 1, "the HTML part and the unreferenced picture are left out: {:?}", pics.keys());
        assert!(pics["pic1@mac"].starts_with("data:image/png;base64,"));
    }

    #[test]
    fn embeds_found_pictures_and_leaves_the_rest() {
        let mut pics = Pictures::new();
        pics.insert("pic1@mac".into(), "data:image/png;base64,AAAA".into());
        let html = r#"<p>Hi</p><img width="300" src="cid:Pic1@Mac" alt="Photo"><img src="cid:other">"#;
        assert_eq!(embed(html, &pics), r#"<p>Hi</p><img width="300" src="data:image/png;base64,AAAA" alt="Photo"><img src="cid:other">"#);
    }

    #[test]
    fn caps_sizes_and_survives_nonsense() {
        let wanted = vec!["pic1@mac".to_string()];
        assert!(pictures_within(raw().as_bytes(), &wanted, PNG.len() - 1, MAX_TOTAL).unwrap().is_empty(), "too big alone");
        assert!(pictures_within(raw().as_bytes(), &wanted, MAX_PICTURE, PNG.len() - 1).unwrap().is_empty(), "too big in all");
        assert!(pictures(b"", &wanted).map(|p| p.is_empty()).unwrap_or(true));
        assert!(referenced("<img src=\"cid:é").len() == 1 && referenced("<img src=\"cid").is_empty() && referenced("<img").is_empty());
        assert_eq!(key("%4"), "%4", "a cut-off escape stays as it was");
        assert_eq!(key("%e2%82%ac"), "€");
    }

    #[test]
    fn knows_pictures_from_other_parts() {
        assert_eq!(picture_type(PNG, None), Some("image/png"));
        assert_eq!(picture_type(b"\0\0\0\x18ftypheic....", None), Some("image/heic"));
        assert_eq!(picture_type(b"<svg onload=x>", Some("image/svg+xml")), None);
        assert_eq!(picture_type(b"???", Some("image/jpeg")), Some("image/jpeg"));
        assert_eq!(picture_type(b"???", Some("text/html")), None);
    }
}
