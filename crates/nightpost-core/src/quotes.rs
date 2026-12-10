//! The earlier messages quoted under a reply, found so a reader can fold
//! them away behind "•••", as Mail and Gmail do.
//!
//! Plain text is split into runs of new and quoted lines ([`text_parts`]).
//! HTML gets the trailing quote wrapped in a `<details>` ([`fold_html`]),
//! which opens with a tap and needs no script, so it works in the phone's
//! web view with JavaScript off.
//!
//! The HTML side is careful rather than thorough: it folds only when it
//! can see the quote is the last thing in the email, something is written
//! above it, and wrapping it keeps the page's nesting intact. Anything
//! else is shown as it came, since hiding someone's words by mistake is
//! worse than showing a quote.

/// A run of lines from a plain-text email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPart {
    /// The lines, without blank lines at either end.
    pub text: String,
    /// Quoted from an earlier message (fold it away).
    pub quoted: bool,
}

/// Outlook's line above a quoted message, in plain text.
fn outlook_header(line: &str, next: Option<&str>) -> bool {
    let l = line.trim();
    l.eq_ignore_ascii_case("-----Original Message-----")
        || (l.starts_with("From: ") && next.is_some_and(|n| n.trim_start().starts_with("Sent: ")))
}

/// "On Mon, 1 Dec 2026, Ann wrote:", which Gmail sometimes breaks before
/// "wrote:".
fn attribution(line: &str, next: Option<&str>) -> bool {
    let l = line.trim();
    l.starts_with("On ") && (l.ends_with("wrote:") || next.is_some_and(|n| n.trim() == "wrote:"))
}

/// Plain text split into new and quoted runs, in order, each trimmed of
/// blank lines at its ends. Lines starting `>` and their "On … wrote:"
/// are quoted; so is everything from an Outlook "From:/Sent:" header on,
/// since Outlook doesn't mark the lines it quotes. Text with no quote
/// comes back as one part.
pub fn text_parts(text: &str) -> Vec<TextPart> {
    let lines: Vec<&str> = text.lines().collect();
    let mut parts: Vec<TextPart> = Vec::new();
    let push = |text: String, quoted: bool, parts: &mut Vec<TextPart>| {
        let text = text.trim_matches('\n').trim_end().to_string();
        if !text.trim().is_empty() {
            parts.push(TextPart { text, quoted });
        }
    };
    let mut run = String::new();
    let mut quoted = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let next = lines.get(i + 1).copied();
        if outlook_header(line, next) {
            push(std::mem::take(&mut run), quoted, &mut parts);
            push(lines[i..].join("\n"), true, &mut parts);
            return parts;
        }
        let is_quote = line.trim_start().starts_with('>') || attribution(line, next) || (quoted && line.trim() == "wrote:");
        // A blank line inside a quote belongs to it.
        let same = is_quote == quoted || (quoted && line.trim().is_empty());
        if !same {
            push(std::mem::take(&mut run), quoted, &mut parts);
            quoted = is_quote;
        }
        run.push_str(line);
        run.push('\n');
        i += 1;
    }
    push(run, quoted, &mut parts);
    if parts.is_empty() {
        parts.push(TextPart { text: text.to_string(), quoted: false });
    }
    parts
}

/// The class on the `<details>` [`fold_html`] adds, for styling.
pub const FOLD_CLASS: &str = "nightpost-fold";

/// What a tap on the fold reads. Inline styles, so an email's own CSS
/// can't hide or restyle it.
const SUMMARY: &str = "<summary aria-label=\"Show quoted text\" style=\"display:inline-block;list-style:none;cursor:pointer;margin:10px 0;padding:0 9px;\
border-radius:9px;background:#e6e6eb;color:#5b5b60;font:700 12px/18px -apple-system,system-ui,sans-serif;letter-spacing:1px;\">•••</summary>";

/// Emails bigger than this are shown as they are: folding is a nicety,
/// not worth the time on a huge one.
const MAX_FOLD: usize = 4 << 20;

/// `html` with the quoted messages at its end folded into a `<details>`
/// (class [`FOLD_CLASS`]), or unchanged when there's no quote, nothing
/// above it, text after it, or it's a forward.
pub fn fold_html(html: &str) -> String {
    match fold_range(html) {
        Some((start, end)) => format!("{}<details class=\"{FOLD_CLASS}\">{SUMMARY}{}</details>{}", &html[..start], &html[start..end], &html[end..]),
        None => html.to_string(),
    }
}

/// Elements that never have content or an end tag.
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Elements whose content is text, not tags.
const RAW: &[&str] = &["script", "style", "title", "textarea", "xmp"];

/// Parents a `<details>` can sit in without the browser moving it: inside
/// a `<p>`, `<span>` or `<a>` it would break the page apart.
const BLOCK: &[&str] = &["body", "div", "blockquote", "td", "th", "li", "section", "article", "main", "center"];

/// One tag in an email, as [`tags`] finds it. Comments, doctypes and
/// `<?xml?>` are tags named `!`, so their text never counts as shown.
struct Tag {
    start: usize,
    end: usize,
    name: String,
    close: bool,
}

/// The tags in `html` (`lower` is it in lower case), in order, skipping the
/// contents of scripts and styles.
fn tags(html: &str, lower: &str) -> Vec<Tag> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(off) = lower.get(at..).and_then(|s| s.find('<')) {
        let start = at + off;
        let rest = &lower[start + 1..];
        if rest.starts_with("!--") {
            let end = rest.find("-->").map(|e| start + 1 + e + 3).unwrap_or(lower.len());
            out.push(Tag { start, end, name: "!".into(), close: false });
            at = end;
            continue;
        }
        if rest.starts_with(['!', '?']) {
            let end = crate::email_view::tag_end(html, start);
            out.push(Tag { start, end, name: "!".into(), close: false });
            at = end;
            continue;
        }
        let close = rest.starts_with('/');
        let after = &rest[usize::from(close)..];
        // A bare "<" in text ("a < b").
        if !after.starts_with(|c: char| c.is_ascii_alphabetic()) {
            at = start + 1;
            continue;
        }
        let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let end = crate::email_view::tag_end(html, start);
        at = end;
        if !close && RAW.contains(&name.as_str()) {
            let closing = format!("</{name}");
            at = lower.get(end..).and_then(|s| s.find(&closing)).map(|e| end + e).unwrap_or(lower.len());
        }
        out.push(Tag { start, end, name, close });
    }
    out
}

/// Where an element's content ends (its end tag's start) and where the
/// element itself ends (after its end tag). Both are where the next
/// element begins when its end tag was left out, and the end of the email
/// when it never closes.
#[derive(Clone, Copy)]
struct End {
    content: usize,
    element: usize,
}

/// Each tag's parent (an index into `tags`) and, for open tags, where it
/// ends. Built as a browser would, roughly: stray end tags are ignored and
/// the end tags emails leave out (`</p>`, `</li>`, cells) are implied.
fn tree(tags: &[Tag], len: usize) -> (Vec<Option<usize>>, Vec<End>) {
    let mut parent = vec![None; tags.len()];
    let mut ends = vec![End { content: len, element: len }; tags.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (i, t) in tags.iter().enumerate() {
        parent[i] = stack.last().copied();
        if t.close {
            // A stray end tag (nothing open by that name) is ignored.
            if let Some(depth) = stack.iter().rposition(|&o| tags[o].name == t.name) {
                let named = stack[depth];
                // Elements left open inside it end where its end tag starts.
                for o in stack.drain(depth..) {
                    ends[o] = End { content: t.start, element: t.start };
                }
                ends[named].element = t.end;
                parent[i] = stack.last().copied();
            }
            continue;
        }
        let sibling = |a: &str, b: &str| a == b || matches!((a, b), ("td" | "th", "td" | "th"));
        if let Some(&top) = stack.last() {
            if matches!(t.name.as_str(), "p" | "li" | "td" | "th" | "tr" | "dt" | "dd" | "option") && sibling(&tags[top].name, &t.name) {
                ends[top] = End { content: t.start, element: t.start };
                stack.pop();
                parent[i] = stack.last().copied();
            }
        }
        if t.name == "!" || VOID.contains(&t.name.as_str()) {
            ends[i] = End { content: t.end, element: t.end };
        } else {
            stack.push(i);
        }
    }
    (parent, ends)
}

/// What starts a quote.
#[derive(PartialEq)]
enum Marker {
    /// The quote is this element, and any quotes right after it.
    Element,
    /// Everything from here to the end of the parent is quoted: Outlook
    /// doesn't wrap the earlier message, it just writes it underneath.
    Tail,
}

/// Whether tag `t` starts a quote, and how.
fn marker(html: &str, t: &Tag) -> Option<Marker> {
    if t.close || t.name == "!" {
        return None;
    }
    let tag = &html[t.start..t.end];
    let attr = |name| crate::html_clean::tag_attr(tag, name).unwrap_or_default().to_ascii_lowercase();
    let (class, id) = (attr("class"), attr("id"));
    // Gmail, Yahoo, Thunderbird's "On … wrote:" and NightPost's own replies.
    if class.split_whitespace().any(|c| matches!(c, "gmail_quote" | "gmail_quote_container" | "yahoo_quoted" | "moz-cite-prefix" | "nightpost-quote"))
        // Apple Mail and Thunderbird.
        || (t.name == "blockquote" && attr("type") == "cite")
    {
        return Some(Marker::Element);
    }
    // Outlook on the web and new Outlook, above the earlier message.
    matches!(id.as_str(), "appendonsend" | "divrplyfwdmsg" | "mail-editor-reference-message-container").then_some(Marker::Tail)
}

/// Whether `html[a..b]` shows anything: text other than spaces, or a
/// picture. `tags` are all of `html`'s.
fn shows(html: &str, tags: &[Tag], a: usize, b: usize) -> bool {
    let mut at = a;
    let mut in_raw = false;
    for t in tags.iter().filter(|t| t.start >= a && t.end <= b) {
        // The text of a script or style isn't shown.
        if !in_raw && t.start > at && visible_text(&html[at..t.start]) {
            return true;
        }
        if !t.close && matches!(t.name.as_str(), "img" | "video") {
            return true;
        }
        in_raw = !t.close && RAW.contains(&t.name.as_str());
        at = t.end;
    }
    !in_raw && at < b && visible_text(&html[at..b])
}

/// Text with something in it besides spaces, `&nbsp;` and invisible padding.
fn visible_text(s: &str) -> bool {
    let s = s.replace("&nbsp;", " ").replace("&#160;", " ").replace("&zwnj;", "").replace("&#8203;", "");
    s.chars().any(|c| !c.is_whitespace() && !matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{034f}'))
}

/// The byte range of `html` to fold, if any (see [`fold_html`]).
fn fold_range(html: &str) -> Option<(usize, usize)> {
    if html.len() > MAX_FOLD {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    let tags = tags(html, &lower);
    let (parent, ends) = tree(&tags, html.len());
    let (mut cur, kind) = tags.iter().enumerate().find_map(|(i, t)| marker(html, t).map(|k| (i, k)))?;
    let is_root = |i: Option<usize>| i.is_none_or(|p| matches!(tags[p].name.as_str(), "body" | "html"));
    // Climb while the quote is all its parent holds so far, so the fold
    // takes in the whole quote (Apple Mail puts "On … wrote:" in a <div>
    // of its own, with the quote after it).
    while !is_root(parent[cur]) {
        let p = parent[cur]?;
        if shows(html, &tags, tags[p].end, tags[cur].start) {
            break;
        }
        cur = p;
    }
    // Guard: a <details> anywhere but in a block would be moved by the browser.
    if let Some(p) = parent[cur] {
        if !BLOCK.contains(&tags[p].name.as_str()) && tags[p].name != "html" {
            return None;
        }
    }
    let start = tags[cur].start;
    let parent_end = match parent[cur] {
        Some(p) if !is_root(Some(p)) => ends[p].content,
        _ => tags.iter().find(|t| t.close && matches!(t.name.as_str(), "body" | "html") && t.start >= start).map_or(html.len(), |t| t.start),
    };
    let end = match kind {
        Marker::Tail => parent_end,
        Marker::Element => {
            // The quote, then any more quotes right after it (Apple Mail's
            // quote follows the attribution's own).
            let mut end = ends[cur].element;
            while let Some((j, next)) = tags.iter().enumerate().find(|(j, t)| t.start >= end && parent[*j] == parent[cur] && !t.close && t.name != "!") {
                if next.start >= parent_end || shows(html, &tags, end, next.start) || marker(html, next) != Some(Marker::Element) {
                    break;
                }
                end = ends[j].element;
            }
            end
        }
    };
    let body_start = tags.iter().find(|t| !t.close && t.name == "body").map_or(0, |t| t.end);
    // Something must be written above the quote (else it's a forward, or
    // the whole email would fold away), and nothing below it (an answer
    // written between quoted lines must stay in sight).
    if start < body_start || end <= start || !shows(html, &tags, body_start, start) || shows(html, &tags, end, html.len()) {
        return None;
    }
    // A forward is what the email is for, so it stays open (as the
    // composer leaves it). Only its opening counts: a quote further down
    // may mention an older forward.
    let quoted = &lower[start..end];
    if ["forwarded message", "begin forwarded"].iter().any(|w| quoted.find(w).is_some_and(|i| i < 1500)) {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests;
