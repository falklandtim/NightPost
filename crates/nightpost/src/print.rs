//! Printing a conversation (⌘P), through the system's own print dialog.
//!
//! It prints a page of its own ([`document`]), not the one on screen: black
//! on white whatever the theme, the subject at the top, no buttons or
//! pictures of senders, and every message in the conversation, newest first
//! as on screen. Earlier messages quoted under a reply are left out when
//! the conversation has them anyway, and printed when it's a single email.
//!
//! On screen each HTML email has a frame of its own, but WebKit can't split
//! a frame across pages: a long email would be cut through its lines. Here
//! each goes in a shadow root instead, which flows from page to page and
//! still keeps its styles to itself. [`SCRIPT`] parses each email as a
//! document of its own first, so broken HTML can't spill into the next
//! message either. The Content Security Policy is the reading pane's: no
//! scripts but ours, and remote pictures only if they're shown on screen.
//!
//! The page loads in a web view that's never seen, which then opens the
//! dialog: a sheet on the Mac, GTK's own dialog window on Linux. With the
//! Blitz engine on, printing still goes through WebKit.

use crate::mail_view::{escape, text_html};
use crate::style;
use nightpost_core::inline_images::Pictures;
use nightpost_core::{Contact, Message, MessageId};

/// What to print.
pub struct Page<'a> {
    pub messages: &'a [Message],
    pub remote_images: bool,
    pub nonce: &'a str,
    /// The pictures sent inside a message (`cid:`), once fetched.
    pub pictures: &'a dyn Fn(MessageId) -> Option<&'a Pictures>,
}

/// How long to wait for web pictures before printing without them.
const PICTURES_WAIT_MS: u32 = 10_000;

/// The conversation as one HTML page, to print.
pub fn document(page: &Page) -> String {
    // A single email prints whole; see the notes at the top.
    let whole = page.messages.len() == 1;
    let subject = page.messages.last().map(|m| title(&m.subject)).unwrap_or_default();
    let mut body = format!("<h1>{}</h1>", escape(&subject));
    let mut emails: Vec<String> = Vec::new();
    for m in page.messages.iter().rev() {
        body.push_str("<section>");
        body.push_str(&heading(m));
        match m.body_html.as_deref().filter(|h| !h.trim().is_empty()) {
            Some(html) => {
                body.push_str(&format!("<div class=email data-n={}></div>", emails.len()));
                emails.push(email(html, (page.pictures)(m.id), whole));
            }
            None => body.push_str(&text_html(&m.body_text)),
        }
        body.push_str("</section>");
    }
    // `<` escaped, so nothing in an email can end the script.
    let emails = serde_json::to_string(&emails).unwrap_or_else(|_| "[]".into()).replace('<', "\\u003c");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title>\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\"><style>{CSS}{quotes}</style></head><body>{body}\
         <script nonce=\"{nonce}\">var EMAILS = {emails}, WHOLE = {whole}, WAIT = {PICTURES_WAIT_MS};{SCRIPT}</script></body></html>",
        title = escape(&subject),
        policy = escape(&nightpost_core::mail_html::csp(page.nonce, page.remote_images)),
        quotes = if whole { "" } else { "details.quote { display: none; }" },
        nonce = page.nonce,
    )
}

/// The print job's name, and the heading: the subject.
pub fn title(subject: &str) -> String {
    let subject = subject.trim();
    if subject.is_empty() { "(no subject)".into() } else { subject.to_string() }
}

/// Who wrote it, to whom and when, and what came with it.
fn heading(m: &Message) -> String {
    let line = |label: &str, people: &[Contact]| {
        if people.is_empty() {
            return String::new();
        }
        format!("<div>{label}: {}</div>", escape(&people.iter().map(person).collect::<Vec<_>>().join(", ")))
    };
    let files: Vec<String> = m.attachments.iter().map(|a| format!("{} ({})", a.filename, crate::attachments::human_size(a.size))).collect();
    let files = if files.is_empty() { String::new() } else { format!("<div>Attachments: {}</div>", escape(&files.join(", "))) };
    format!(
        "<header><div class=from><b>{}</b><span>{}</span></div>{}{}{files}</header>",
        escape(&person(&m.from)),
        escape(&style::long_date(m.date)),
        line("To", &m.to),
        line("Cc", &m.cc),
    )
}

/// "Name <address>", or just the address. (Not `to_header`, which encodes
/// names for sending.)
fn person(c: &Contact) -> String {
    if c.name.is_empty() { c.email.clone() } else { format!("{} <{}>", c.name, c.email) }
}

/// An email's HTML, cleaned as the reading pane cleans it. Its quoted
/// earlier messages are marked, for the page to drop, unless it's `whole`.
fn email(html: &str, pictures: Option<&Pictures>, whole: bool) -> String {
    let (clean, _) = nightpost_core::html_clean::clean(html);
    let clean = if whole { clean } else { nightpost_core::quotes::fold_html(&clean) };
    match pictures {
        Some(p) => nightpost_core::inline_images::embed(&clean, p),
        None => clean,
    }
}

const CSS: &str = "
:root { color-scheme: light; }
html, body { margin: 0; background: #fff; color: #000; font: 13px/1.45 -apple-system, system-ui, sans-serif;
  -webkit-print-color-adjust: exact; print-color-adjust: exact; }
h1 { font-size: 19px; line-height: 1.3; margin: 0 0 12px; }
section { border-top: 1px solid #999; padding: 8px 0 20px; }
header { color: #444; font-size: 11.5px; margin-bottom: 12px; overflow-wrap: anywhere; break-inside: avoid; break-after: avoid; }
.from { display: flex; justify-content: space-between; gap: 16px; color: #000; font-size: 13px; }
.from span { flex: none; color: #444; font-size: 11.5px; }
a { color: inherit; }
.text { white-space: pre-wrap; overflow-wrap: anywhere; }
.quote summary { display: none; }
.quoted { border-left: 2px solid #bbb; padding-left: 10px; color: #444; }
.email { position: relative; }
";

/// Puts each email in its place, then says the page is ready once its
/// pictures have loaded (the load event waits for them), or after `WAIT`.
/// An email's own `<html>` and `<body>` go in with it, so its rules for
/// them still work. Nothing in an email can sit outside its own section:
/// `contain: paint` holds even `position: fixed`.
const SCRIPT: &str = r#"
document.querySelectorAll('.email').forEach(function (host) {
  var doc = new DOMParser().parseFromString(EMAILS[+host.dataset.n] || '', 'text/html');
  doc.querySelectorAll('script, meta, base, link, iframe, frame, object, embed').forEach(function (e) { e.remove(); });
  doc.querySelectorAll('details').forEach(function (d) {
    if (!WHOLE && d.classList.contains('nightpost-fold')) d.remove(); else d.open = true;
  });
  doc.querySelectorAll('img').forEach(function (i) { i.loading = 'eager'; });
  var root = host.attachShadow({ mode: 'open' });
  var css = document.createElement('style');
  css.textContent = ':host{contain:paint} html,body{display:block;margin:0;padding:0} body{font:13px/1.45 -apple-system,system-ui,sans-serif;overflow-wrap:break-word} img{max-width:100%;height:auto} tr,img{break-inside:avoid}';
  root.appendChild(css);
  root.appendChild(document.importNode(doc.documentElement, true));
});
var told = false;
function ready() {
  if (told) return;
  told = true;
  document.documentElement.dataset.ready = '1';
  if (window.ipc) window.ipc.postMessage('ready');
}
addEventListener('load', ready);
setTimeout(ready, WAIT);
"#;

/// Load `html` out of sight, then ask how to print it. `title` names the
/// print job (and a PDF saved from the dialog). Returns at once; an error
/// means printing couldn't start.
pub fn print(html: String, title: &str) -> anyhow::Result<()> {
    imp::print(html, title)
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::mac_web;
    use anyhow::{anyhow, bail};
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSPrintInfo, NSPrintingPaginationMode, NSWindow};
    use objc2_foundation::{NSCopying, NSPoint, NSRect, NSSize, NSString};
    use std::cell::RefCell;

    /// The page's edge, in points (half an inch).
    const MARGIN: f64 = 36.0;

    struct Job {
        web: mac_web::View,
        window: Retained<NSWindow>,
        title: String,
    }

    thread_local! {
        /// The page being printed. Kept until the next one: the dialog and
        /// the printing after it both draw from it, and AppKit doesn't say
        /// simply when it has finished with it.
        static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
    }

    pub(super) fn print(html: String, title: &str) -> anyhow::Result<()> {
        let mtm = MainThreadMarker::new().ok_or_else(|| anyhow!("not on the main thread"))?;
        let window = NSApplication::sharedApplication(mtm).mainWindow().ok_or_else(|| anyhow!("no window to print from"))?;
        // Its dialog is open: replacing the job would pull its page away.
        if window.attachedSheet().is_some() {
            bail!("a dialog is already open");
        }
        let info = NSPrintInfo::sharedPrintInfo();
        let paper = info.paperSize();
        let rule = crate::web_host::FirstLoadOnly::default();
        let web = mac_web::View::new(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(paper.width, paper.height)),
            mac_web::Options {
                child: true,
                background: eframe::egui::Color32::WHITE,
                on_message: Box::new(|m| {
                    if m == "ready" {
                        show_dialog();
                    }
                }),
                on_navigate: Some(Box::new(move |url, _| rule.allow(&url))),
            },
        );
        web.load_html(&html);
        JOB.with(|j| j.replace(Some(Job { web, window, title: title.to_string() })));
        Ok(())
    }

    /// The page is ready: open the print sheet over the main window.
    /// WebKit calls this from its own message, not in the middle of one of
    /// egui's frames, which the sheet would hold up.
    fn show_dialog() {
        JOB.with(|j| {
            let j = j.borrow();
            let Some(job) = j.as_ref() else { return };
            let info = NSPrintInfo::sharedPrintInfo().copy();
            info.setTopMargin(MARGIN);
            info.setBottomMargin(MARGIN);
            info.setLeftMargin(MARGIN);
            info.setRightMargin(MARGIN);
            info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
            info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
            // SAFETY: a plain WebKit call on the main thread, on a live view.
            let op = unsafe { job.web.view.printOperationWithPrintInfo(&info) };
            op.setJobTitle(Some(&NSString::from_str(&job.title)));
            // WebKit gives its printing view no size, and prints nothing
            // until it has one.
            if let Some(v) = op.view() {
                v.setFrame(job.web.view.frame());
            }
            log::info!("print: opening the dialog");
            // SAFETY: no delegate, so no selector or context to get wrong.
            unsafe { op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(&job.window, None, None, std::ptr::null_mut()) };
        });
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::cell::RefCell;
    use std::time::Duration;
    use webkit6::prelude::*;
    use webkit6::{glib, gtk, LoadEvent, PrintOperation, WebView};

    thread_local! {
        /// The page being printed, and its window, which is never shown
        /// (as the reading pane's in `mail_view`). Kept until the next one.
        /// Only touched on the GTK thread.
        static JOB: RefCell<Option<(gtk::Window, WebView)>> = const { RefCell::new(None) };
        /// The dialog is open.
        static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub(super) fn print(html: String, title: &str) -> anyhow::Result<()> {
        // Asked for here, on the main window's thread, before GTK shows it.
        let token = crate::web_host::activation_token();
        let title = title.to_string();
        let started = crate::web_host::on_gtk_thread(move || {
            if OPEN.get() {
                return;
            }
            load(&html, move |view| show_dialog(view, &title, token));
        });
        anyhow::ensure!(started, "it needs WebKitGTK, which didn't start");
        Ok(())
    }

    /// Load the page out of sight, and call `then` once it's all there, or
    /// after the page's own limit for slow pictures.
    pub(super) fn load(html: &str, then: impl FnOnce(&WebView) + 'static) {
        let view = WebView::new();
        crate::web_host::first_load_only(&view);
        let then = RefCell::new(Some(then));
        let once = std::rc::Rc::new(move |v: &WebView| {
            if let Some(f) = then.take() {
                f(v);
            }
        });
        let loaded = once.clone();
        view.connect_load_changed(move |v, ev| {
            if ev == LoadEvent::Finished {
                // Not from inside WebKit's own signal: the dialog runs a
                // loop of its own until it's answered.
                let (v, loaded) = (v.clone(), loaded.clone());
                glib::idle_add_local_once(move || loaded(&v));
            }
        });
        let late = view.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(u64::from(super::PICTURES_WAIT_MS)), move || {
            if let Some(v) = late.upgrade() {
                once(&v);
            }
        });
        let window = gtk::Window::new();
        window.set_child(Some(&view));
        WidgetExt::realize(&window);
        WidgetExt::realize(&view);
        view.set_size_request(800, 1000);
        view.allocate(800, 1000, -1, None);
        view.load_html(html, None);
        if let Some((old, _)) = JOB.with(|j| j.replace(Some((window, view)))) {
            old.destroy();
        }
    }

    /// Open GTK's print dialog for the page, and print if it's accepted.
    fn show_dialog(view: &WebView, title: &str, token: Option<String>) {
        let op = PrintOperation::new(view);
        // The name offered for "Print to File".
        let settings = gtk::PrintSettings::new();
        settings.set(gtk::PRINT_SETTINGS_OUTPUT_BASENAME, Some(&nightpost_core::engine::safe_filename(title)));
        op.set_print_settings(&settings);
        op.connect_failed(|_, e| log::warn!("print: {e}"));
        op.connect_finished(|_| log::info!("print: done"));
        if let Some(t) = token {
            // Once the compositor has mapped it: KDE would leave it behind
            // the main window.
            glib::timeout_add_local_once(Duration::from_millis(400), move || {
                let dialog = gtk::Window::list_toplevels().into_iter().filter_map(|w| w.downcast::<gtk::Window>().ok()).find(|w| w.type_().name() == "GtkPrintUnixDialog");
                if let Some(d) = dialog {
                    crate::web_host::activate(&d, &t);
                }
            });
        }
        OPEN.set(true);
        op.run_dialog(None::<&gtk::Window>);
        OPEN.set(false);
    }

    /// Tests: print the page to the PDF file `out`, with no dialog.
    #[cfg(test)]
    pub(super) fn to_pdf(html: String, out: &std::path::Path) -> Result<(), String> {
        let uri = glib::filename_to_uri(out, None).map_err(|e| e.to_string())?;
        let (tx, rx) = std::sync::mpsc::channel();
        crate::web_host::on_gtk_thread(move || {
            load(&html, move |view| {
                let op = PrintOperation::new(view);
                let settings = gtk::PrintSettings::new();
                settings.set_printer("Print to File");
                settings.set(gtk::PRINT_SETTINGS_OUTPUT_URI, Some(uri.as_str()));
                settings.set(gtk::PRINT_SETTINGS_OUTPUT_FILE_FORMAT, Some("pdf"));
                op.set_print_settings(&settings);
                let failed = tx.clone();
                op.connect_failed(move |_, e| {
                    let _ = failed.send(Err(e.to_string()));
                });
                // Holds the operation until it's done.
                let keep = RefCell::new(None);
                let keep = std::rc::Rc::new(keep);
                let held = keep.clone();
                op.connect_finished(move |_| {
                    let _ = tx.send(Ok(()));
                    let held = held.clone();
                    glib::idle_add_local_once(move || drop(held.take()));
                });
                op.print();
                keep.replace(Some(op));
            });
        });
        rx.recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string())?
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    pub(super) fn print(_html: String, _title: &str) -> anyhow::Result<()> {
        anyhow::bail!("printing isn't available on this system")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, text: &str, html: Option<&str>) -> Message {
        let raw = format!("From: Maya Chen <maya@example.com>\r\nTo: Alex <alex@example.com>\r\nSubject: Plans & <b>dates</b>\r\nMessage-ID: <{id}@example.com>\r\nDate: Tue, 3 Nov 2026 10:00:00 +0000\r\n\r\n{text}\r\n");
        let mut m = nightpost_core::parse::parse_message(raw.as_bytes(), 1, 1, id as u32).unwrap();
        m.id = id;
        m.body_html = html.map(str::to_string);
        m
    }

    fn page(messages: &[Message]) -> String {
        document(&Page { messages, remote_images: false, nonce: "n1", pictures: &|_| None })
    }

    #[test]
    fn prints_every_message_with_its_heading() {
        let doc = page(&[msg(1, "First one", None), msg(2, "Second one", None)]);
        assert!(doc.contains("<h1>Plans &amp; &lt;b&gt;dates&lt;/b&gt;</h1>"), "{doc}");
        assert!(doc.contains("Maya Chen &lt;maya@example.com&gt;") && doc.contains("To: Alex &lt;alex@example.com&gt;"));
        assert!(doc.find("Second one") < doc.find("First one"), "newest first, as on screen");
        assert!(!doc.contains("nightpost://"), "no buttons");
        assert_eq!(title("  "), "(no subject)");
    }

    /// The earlier messages are in the conversation already; a single
    /// email's are nowhere else, so they print.
    #[test]
    fn quotes_print_only_with_a_single_email() {
        let reply = "Yes\r\n\r\nOn Monday Ann wrote:\r\n> Lunch?";
        let hides = "details.quote { display: none; }";
        assert!(!page(&[msg(1, reply, None)]).contains(hides));
        assert!(page(&[msg(1, reply, None), msg(2, reply, None)]).contains(hides));
        let html = "<p>Yes</p><blockquote type=cite><p>Lunch?</p></blockquote>";
        let marked = "class=\\\"nightpost-fold\\\"";
        assert!(!page(&[msg(1, "", Some(html))]).contains(marked));
        assert!(page(&[msg(1, "", Some(html)), msg(2, "", Some(html))]).contains(marked));
    }

    /// An email is data to the page: it can't end the script it's in, and
    /// the policy lets no script of its own run.
    #[test]
    fn emails_cant_break_out_of_the_page() {
        let doc = page(&[msg(1, "", Some("<p>Hi</p></script></template><script>evil()</script><!-- <h1>x"))]);
        assert_eq!(doc.matches("</script>").count(), 1, "{doc}");
        assert!(doc.contains("script-src 'nonce-n1'") && !doc.contains("https: http:"));
        assert!(!doc.contains("<!--"));
    }

    /// Prints a long email and a second message to a PDF with WebKitGTK:
    /// it runs over several pages, with nothing lost.
    #[cfg(target_os = "linux")]
    #[test]
    fn long_emails_run_over_pages() {
        assert!(crate::web_host::init(&eframe::egui::Context::default()), "GTK didn't start");
        let long: String = (1..=200).map(|i| format!("<p>Paragraph number{i}</p>")).collect();
        let html = format!("<style>body{{color:#123456}} header{{display:none}}</style>{long}<!-- never closed");
        let out = std::env::temp_dir().join(format!("nightpost-print-{}.pdf", std::process::id()));
        imp::to_pdf(page(&[msg(1, "Older text", None), msg(2, "", Some(&html))]), &out).unwrap();
        let pdf = std::fs::read(&out).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        // Kept to look at, with NIGHTPOST_SHOTS.
        if let Some(d) = std::env::var_os("NIGHTPOST_SHOTS") {
            std::fs::write(std::path::Path::new(&d).join("print.pdf"), &pdf).unwrap();
        }
        // poppler-utils, where it's installed.
        let Ok(text) = std::process::Command::new("pdftotext").arg(&out).arg("-").output() else { return };
        let _ = std::fs::remove_file(&out);
        let text = String::from_utf8_lossy(&text.stdout).to_string();
        assert!(text.matches('\u{c}').count() >= 3, "several pages: {text}");
        for i in 1..=200 {
            assert_eq!(text.lines().filter(|l| l.trim() == format!("Paragraph number{i}")).count(), 1, "paragraph {i}");
        }
        assert!(text.contains("Older text") && text.contains("maya@example.com"), "{text}");
    }
}
