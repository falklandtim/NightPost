//! HTML email drawn by Blitz, when Preferences → Appearance →
//! Email engine is set to Blitz (experimental).
//!
//! Blitz (DioxusLabs: Stylo for CSS, Taffy for layout, Parley for text) lays
//! an email out and paints it on the CPU with vello_cpu. The picture is shown
//! as egui textures in the message card. Unlike the WebKitGTK view
//! (`mail_view.rs`, a picture of a hidden window), the text can be selected:
//! a drag sets Blitz's own text selection, which it paints, and Ctrl+C or the
//! right-click menu copies it. Blitz runs no JavaScript.
//!
//! The earlier messages quoted at the end of a reply are folded behind
//! "•••" (`quotes::fold_html`, a `<details>`, as in the WebKit view); a
//! click on it opens or shuts the quote and fits the email to its new height.
//!
//! Every picture, style sheet or font an email asks for comes through
//! `blitz_net::Net`: pictures written into the email, and web content only
//! when it's allowed for the conversation, fetched off the UI thread.
//!
//! With a dark theme and "Match emails to a dark theme" on, each email is
//! recoloured to match (`blitz_dark.rs`), as in the WebKit view; otherwise
//! it's shown with dark text, on white paper in a dark theme.
//!
//! Each body is laid out once per width, scale, theme and remote setting,
//! kept while its conversation is open, laid out again when a fetched
//! picture arrives, and repainted when that or its selection changes.
//! Blitz is a pre-release, so a panic inside it is caught: that email falls
//! back to its plain text, and the app carries on.

use crate::style::Colors;
use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{local_name, BaseDocument, DocumentConfig, FontContext, NodeId};
use blitz_html::HtmlDocument;
use super::blitz_dark;
use super::blitz_net::{Fetch, Net, Pool};
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{ColorScheme, Viewport};
use eframe::egui;
use nightpost_core::email_dark::Palette;
use nightpost_core::inline_images::Pictures;
use nightpost_core::{Message, MessageId};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The tallest email drawn, in points. Longer ones are cut, with a note.
const MAX_HEIGHT: f32 = 20_000.0;
/// At most this many pixels in one painted email (64 MB of RGBA), so a long
/// email on a HiDPI screen can't take hundreds of megabytes.
const MAX_PIXELS: f32 = 16_000_000.0;
/// The short viewport an email is first laid out in, to find its height.
const MEASURE_HEIGHT: f32 = 40.0;
/// Layout passes while resources arrive. Loads are answered at once, so two
/// or three settle it; more would mean something keeps changing.
const MAX_PASSES: usize = 6;
/// Space around an email shown on white "paper" in a dark theme (when it
/// isn't recoloured).
const PAPER_PAD: f32 = 12.0;

/// What the user did in an email that the app acts on.
pub(super) enum Click {
    /// A link: open it in the browser.
    Link(String),
    /// "Load images" for this conversation.
    LoadImages,
}

/// What a body's picture was made for: change any of them and it's redrawn.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    width_px: u32,
    scale_bits: u32,
    /// The theme it's recoloured to match, if it is.
    recolor: Option<Palette>,
    /// Web pictures allowed (laid out again with them when this changes).
    remote: bool,
    /// How many pictures sent inside the email (`cid:`) have been fetched
    /// and put in it: laid out again when they arrive.
    pictures: usize,
}

/// One email, laid out, with its picture.
struct Body {
    key: Key,
    doc: BaseDocument,
    /// Elements recoloured for a dark theme so far.
    recolored: HashSet<NodeId>,
    /// Texture, top and height, in points within the email.
    tiles: Vec<(egui::TextureHandle, f32, f32)>,
    /// The email's size in points (after any cut).
    size: egui::Vec2,
    /// It was taller than [`MAX_HEIGHT`] and is cut short.
    cut: bool,
    /// It asks for content from the web.
    remote: bool,
    /// The selection changed, so the picture needs painting again.
    dirty: bool,
    /// Where the email was drawn last frame, on screen.
    shown_at: egui::Rect,
}

/// Every HTML email in the open conversation drawn by Blitz.
pub(super) struct Bodies {
    /// How web content is fetched (`email_view::fetch`, or a test's stand-in).
    fetch: Fetch,
    /// The fetcher threads, started the first time web content is allowed.
    pool: Option<Arc<Pool>>,
    /// Fetched resources handed to Blitz so far, and how many were laid out.
    arrived: Arc<AtomicU64>,
    seen: u64,
    /// The system's fonts, found once (the slow part of the first email).
    fonts: Option<FontContext>,
    bodies: HashMap<MessageId, Body>,
    /// Emails Blitz couldn't draw: shown as text from then on.
    failed: Vec<MessageId>,
    /// Clicks for the app to act on, collected with [`Bodies::take_clicks`].
    clicks: Vec<Click>,
}

impl Bodies {
    pub(super) fn new() -> Self {
        Self::with_fetch(Arc::new(|url: &str| nightpost_core::email_view::fetch(url)))
    }

    fn with_fetch(fetch: Fetch) -> Self {
        Self { fetch, pool: None, arrived: Arc::default(), seen: 0, fonts: None, bodies: HashMap::new(), failed: Vec::new(), clicks: Vec::new() }
    }

    /// Forget emails that aren't in the open conversation any more.
    pub(super) fn keep_only(&mut self, messages: &[Message]) {
        self.bodies.retain(|id, _| messages.iter().any(|m| m.id == *id));
    }

    /// Clicks since last asked: links to open, "Load images".
    pub(super) fn take_clicks(&mut self) -> Vec<Click> {
        std::mem::take(&mut self.clicks)
    }

    /// Draw `m`'s HTML body at the full width available, with web content
    /// if `remote` and the pictures sent inside it once they're fetched,
    /// recoloured to match `dark` if given. False when it has none or Blitz
    /// couldn't draw it: the caller shows the text.
    pub(super) fn show(&mut self, ui: &mut egui::Ui, col: &Colors, m: &Message, remote: bool, pictures: Option<&Pictures>, dark: Option<Palette>) -> bool {
        self.take_arrivals();
        let Some(html) = m.body_html.as_deref().filter(|h| !h.trim().is_empty()) else { return false };
        if self.failed.contains(&m.id) {
            return false;
        }
        // A recoloured email sits straight on the card, as in WebKit.
        let paper = col.p.dark && dark.is_none();
        let pad = if paper { PAPER_PAD } else { 0.0 };
        let width = (ui.available_width() - 2.0 * pad).max(40.0);
        let scale = ui.ctx().pixels_per_point();
        let key = Key { width_px: (width * scale).round() as u32, scale_bits: scale.to_bits(), recolor: dark, remote, pictures: pictures.map_or(0, |p| p.len()) };
        if self.bodies.get(&m.id).is_none_or(|b| b.key != key) {
            // Blitz takes the fetched `data:` pictures straight away, through
            // `Net`'s size check. The cleaner leaves them be: they have no
            // host to be a tracker's.
            let embedded = pictures.map(|p| nightpost_core::inline_images::embed(html, p));
            match self.build(ui.ctx(), m.id, embedded.as_deref().unwrap_or(html), width, scale, key) {
                Some(b) => {
                    self.bodies.insert(m.id, b);
                }
                None => {
                    self.failed.push(m.id);
                    return false;
                }
            }
        }
        match self.interact(ui, col, m.id, pad, paper) {
            Some(click) => {
                self.clicks.extend(click);
                true
            }
            None => {
                self.bodies.remove(&m.id);
                self.failed.push(m.id);
                false
            }
        }
    }

    /// Fetched pictures have arrived: lay the emails out again, so they grow
    /// to fit them, and paint them again.
    fn take_arrivals(&mut self) {
        let now = self.arrived.load(Ordering::SeqCst);
        if now == self.seen {
            return;
        }
        self.seen = now;
        let mut broken = Vec::new();
        for (id, b) in &mut self.bodies {
            if !relayout(b) {
                broken.push(*id);
            }
        }
        for id in broken {
            log::warn!("Blitz couldn't lay out message {id} again; showing its text");
            self.bodies.remove(&id);
            self.failed.push(id);
        }
    }

    /// Lay out and paint a new body, or `None` if Blitz failed.
    fn build(&mut self, ctx: &egui::Context, id: MessageId, html: &str, width: f32, scale: f32, key: Key) -> Option<Body> {
        let (clean, _trackers) = nightpost_core::html_clean::clean(html);
        let clean = nightpost_core::quotes::fold_html(&clean);
        let remote = nightpost_core::html_clean::has_remote_content(&clean);
        let page = page_html(&clean, key.recolor.as_ref());
        let fonts = self.fonts.get_or_insert_with(FontContext::default).clone();
        let pool = if key.remote { Some(self.pool.get_or_insert_with(|| Arc::new(Pool::new(self.fetch.clone()))).clone()) } else { None };
        let net = Arc::new(Net { remote: pool, arrived: self.arrived.clone(), ctx: ctx.clone() });
        // Laid out once, in a short viewport to find its height, then grown
        // to it: a second layout would fetch every web picture twice.
        let laid = catch_unwind(AssertUnwindSafe(|| {
            let mut doc = layout(&page, width, MEASURE_HEIGHT, scale, &net, &fonts);
            let mut recolored = HashSet::new();
            if let Some(palette) = &key.recolor {
                blitz_dark::recolor(&mut doc, palette, &mut recolored);
            }
            let full = doc.root_element().scroll_height().max(1.0);
            let limit = height_limit(width, scale);
            let height = full.min(limit);
            set_height(&mut doc, width, height, scale);
            (doc, recolored, height, full > limit)
        }));
        let Ok((doc, recolored, height, cut)) = laid else {
            log::warn!("Blitz couldn't lay out message {id}; showing its text");
            return None;
        };
        let mut body = Body { key, doc, recolored, tiles: Vec::new(), size: egui::vec2(width, height), cut, remote, dirty: true, shown_at: egui::Rect::NOTHING };
        repaint(ctx, id, &mut body, scale).then_some(body)
    }

    /// Paint the body, handle the pointer and Copy, and return what was
    /// clicked. `None` if a repaint failed (the caller shows the text).
    fn interact(&mut self, ui: &mut egui::Ui, col: &Colors, id: MessageId, pad: f32, paper: bool) -> Option<Option<Click>> {
        let scale = ui.ctx().pixels_per_point();
        let size = self.bodies.get(&id)?.size;
        let (outer, resp) = ui.allocate_exact_size(size + egui::vec2(2.0 * pad, 2.0 * pad), egui::Sense::click_and_drag());
        let rect = outer.shrink(pad);
        let at = |p: egui::Pos2| (p.x - rect.min.x, p.y - rect.min.y);
        let mut link = None;
        if resp.drag_started() {
            // Start from where the button went down, not where the drag was noticed.
            let origin = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            self.clear_selections();
            if let (Some(p), Some(b)) = (origin, self.bodies.get_mut(&id)) {
                let (x, y) = at(p);
                if let Some((node, offset)) = b.doc.find_text_position(x, y) {
                    b.doc.set_text_selection(node, offset, node, offset);
                }
            }
        }
        let b = self.bodies.get_mut(&id)?;
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                let (x, y) = at(p);
                b.dirty |= b.doc.extend_text_selection_to_point(x, y);
            }
        }
        let hovered_link = resp.hover_pos().and_then(|p| link_at(&b.doc, at(p)));
        let hovered_fold = resp.hover_pos().and_then(|p| fold_at(&b.doc, at(p)));
        if hovered_link.is_some() || hovered_fold.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if resp.clicked() {
            link = hovered_link.map(Click::Link);
            if b.doc.has_text_selection() {
                b.doc.clear_text_selection();
                b.dirty = true;
            }
            if let Some(fold) = hovered_fold {
                if !toggle_fold(b, fold) {
                    return None;
                }
            }
        }
        let selected = b.doc.get_selected_text().filter(|t| !t.is_empty());
        if let Some(text) = &selected {
            if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                ui.ctx().copy_text(text.clone());
            }
        }
        resp.context_menu(|ui| {
            if ui.add_enabled(selected.is_some(), egui::Button::new("Copy")).clicked() {
                if let Some(text) = &selected {
                    ui.ctx().copy_text(text.clone());
                }
                ui.close();
            }
        });
        if b.dirty && !repaint(ui.ctx(), id, b, scale) {
            return None;
        }
        b.shown_at = rect;
        if draw(ui, col, b, outer, rect, paper) {
            link = Some(Click::LoadImages);
        }
        Some(link)
    }

    /// Tests: where message `id`'s email was drawn last frame.
    #[cfg(test)]
    pub(super) fn shown_at(&self, id: MessageId) -> Option<egui::Rect> {
        self.bodies.get(&id).map(|b| b.shown_at)
    }

    /// Tests: where on screen the "•••" over message `id`'s quote was
    /// drawn last frame, if it has one.
    #[cfg(test)]
    pub(super) fn fold_spot(&self, id: MessageId) -> Option<egui::Pos2> {
        let b = self.bodies.get(&id)?;
        let r = b.shown_at;
        (0..r.height() as i32).find_map(|y| fold_at(&b.doc, (15.0, y as f32)).map(|_| r.min + egui::vec2(15.0, y as f32 + 2.0)))
    }

    /// Only one email holds a selection at a time, as in a browser.
    fn clear_selections(&mut self) {
        for b in self.bodies.values_mut() {
            if b.doc.has_text_selection() {
                b.doc.clear_text_selection();
                b.dirty = true;
            }
        }
    }
}

/// The email as a page of its own, in the same colours as the WebKit view:
/// dark text, or, when it's to match a dark theme, the theme's colours (and
/// it's recoloured afterwards). The policy is only for the record: Blitz runs no scripts and gets
/// nothing that [`Net`] doesn't hand it.
fn page_html(clean: &str, dark: Option<&Palette>) -> String {
    let policy = nightpost_core::mail_html::csp("", false);
    let colours = dark.map_or_else(|| "body{color:#1d1d1f;}".to_string(), Palette::page_css);
    nightpost_core::mail_html::email_frame(clean, &policy, &colours, false)
}

/// The tallest an email `width` points wide is drawn, in points: at most
/// [`MAX_HEIGHT`] and [`MAX_PIXELS`].
fn height_limit(width: f32, scale: f32) -> f32 {
    MAX_HEIGHT.min(MAX_PIXELS / (width * scale * scale)).max(1.0)
}

/// Give a laid-out email a viewport `height` points tall, so it's painted
/// whole, and lay it out in it.
fn set_height(doc: &mut BaseDocument, width: f32, height: f32, scale: f32) {
    doc.set_viewport(Viewport::new((width * scale).round() as u32, (height * scale).ceil() as u32, scale, ColorScheme::Light));
    doc.resolve(0.0);
}

/// Open or shut the quote fold `details`, and fit the body to its new
/// height (taller or shorter), as `Bodies::build` first did. False if
/// Blitz panicked.
fn toggle_fold(b: &mut Body, details: NodeId) -> bool {
    let scale = f32::from_bits(b.key.scale_bits);
    let width = b.size.x;
    let fitted = catch_unwind(AssertUnwindSafe(|| {
        b.doc.toggle_details_open(details);
        // The page fills at least its viewport, so it's measured in a short
        // one, or a quote that was shut would leave the email as tall.
        set_height(&mut b.doc, width, MEASURE_HEIGHT, scale);
        // What was hidden may not have been styled, and so not recoloured.
        if let Some(palette) = &b.key.recolor {
            blitz_dark::recolor(&mut b.doc, palette, &mut b.recolored);
        }
        let full = b.doc.root_element().scroll_height().max(1.0);
        let limit = height_limit(width, scale);
        let height = full.min(limit);
        set_height(&mut b.doc, width, height, scale);
        (height, full > limit)
    }));
    let Ok((height, cut)) = fitted else {
        return false;
    };
    b.size.y = height;
    b.cut = cut;
    b.dirty = true;
    true
}

/// Lay a body out again after pictures arrived, growing it to fit them
/// (it never shrinks: the page fills at least its viewport), and mark it for
/// painting. False if Blitz panicked.
fn relayout(b: &mut Body) -> bool {
    let scale = f32::from_bits(b.key.scale_bits);
    let (width, old) = (b.size.x, b.size.y);
    let grown = catch_unwind(AssertUnwindSafe(|| {
        b.doc.resolve(0.0);
        // A style sheet or font that arrived late can restyle elements the
        // first pass found nothing to change in.
        if let Some(palette) = &b.key.recolor {
            blitz_dark::recolor(&mut b.doc, palette, &mut b.recolored);
        }
        let full = b.doc.root_element().scroll_height();
        let limit = height_limit(width, scale);
        if full > old + 0.5 && old < limit {
            let height = full.min(limit);
            set_height(&mut b.doc, width, height, scale);
            return Some((height, full > limit));
        }
        None
    }));
    match grown {
        Ok(Some((height, cut))) => {
            b.size.y = height;
            b.cut = cut;
        }
        Ok(None) => {}
        Err(_) => return false,
    }
    b.dirty = true;
    true
}

/// Parse `page` and lay it out in a viewport `width` × `height` points.
fn layout(page: &str, width: f32, height: f32, scale: f32, net: &Arc<Net>, fonts: &FontContext) -> BaseDocument {
    let viewport = Viewport::new((width * scale).round() as u32, (height * scale).ceil() as u32, scale, ColorScheme::Light);
    let config = DocumentConfig { viewport: Some(viewport), net_provider: Some(net.clone() as Arc<dyn NetProvider>), font_ctx: Some(fonts.clone()), ..Default::default() };
    let mut doc = HtmlDocument::from_html(page, config).into_inner();
    for _ in 0..MAX_PASSES {
        doc.resolve(0.0);
        if !doc.has_changes() && !doc.has_pending_critical_resources() {
            break;
        }
    }
    doc
}

/// Paint `body` and cut the picture into texture-sized tiles. False if
/// Blitz panicked or handed back the wrong number of pixels.
fn repaint(ctx: &egui::Context, id: MessageId, body: &mut Body, scale: f32) -> bool {
    let (w, h) = ((body.size.x * scale).round().max(1.0) as u32, (body.size.y * scale).ceil().max(1.0) as u32);
    let doc = &mut body.doc;
    let painted = catch_unwind(AssertUnwindSafe(|| {
        let mut renderer = VelloCpuImageRenderer::new(w, h);
        let mut buf = Vec::with_capacity(w as usize * h as usize * 4);
        renderer.render_to_vec(|scene| blitz_paint::paint_scene(scene, doc, f64::from(scale), w, h, 0, 0), &mut buf);
        buf
    }));
    let Some(buf) = painted.ok().filter(|b| b.len() == w as usize * h as usize * 4) else {
        log::warn!("Blitz couldn't paint message {id}; showing its text");
        return false;
    };
    body.tiles = tiles(ctx, id, &buf, w as usize, h as usize, scale);
    body.dirty = false;
    true
}

/// The picture as textures no taller than the GPU allows.
fn tiles(ctx: &egui::Context, id: MessageId, rgba: &[u8], w: usize, h: usize, scale: f32) -> Vec<(egui::TextureHandle, f32, f32)> {
    let max = ctx.input(|i| i.max_texture_side).max(1024);
    let mut out = Vec::new();
    let mut top = 0;
    while top < h {
        let rows = (h - top).min(max);
        let Some(px) = rgba.get(top * w * 4..(top + rows) * w * 4) else { break };
        let image = egui::ColorImage::from_rgba_premultiplied([w, rows], px);
        let tex = ctx.load_texture(format!("blitz-{id}-{top}"), image, egui::TextureOptions::LINEAR);
        out.push((tex, top as f32 / scale, rows as f32 / scale));
        top += rows;
    }
    out
}

/// Paint the tiles (on white paper in a dark theme), and the notes below.
/// True if "Load images" was clicked.
fn draw(ui: &mut egui::Ui, col: &Colors, b: &Body, outer: egui::Rect, rect: egui::Rect, paper: bool) -> bool {
    let painter = ui.painter_at(outer);
    if paper {
        painter.rect_filled(outer, 6.0, egui::Color32::WHITE);
    }
    for (tex, top, height) in &b.tiles {
        let r = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, *top), egui::vec2(b.size.x, *height));
        if ui.is_rect_visible(r) {
            painter.image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
    }
    let note = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(text).small().color(col.very_subtle));
    };
    if b.cut {
        note(ui, "This email is very long, so the end isn't shown here.");
    }
    // Web content waits for "Load images", as in the WebKit view.
    if b.remote && !b.key.remote {
        ui.add_space(6.0);
        return ui
            .horizontal(|ui| {
                ui.label(egui::RichText::new("Pictures from the web are hidden to protect your privacy.").small().color(col.very_subtle));
                ui.link(egui::RichText::new("Load images").small()).clicked()
            })
            .inner;
    }
    false
}

/// The address of the link at `(x, y)` (points within the email), if any.
fn link_at(doc: &BaseDocument, (x, y): (f32, f32)) -> Option<String> {
    let mut id = Some(doc.hit(x, y)?.node_id);
    while let Some(node) = id.and_then(|i| doc.get_node(i)) {
        if node.element_data().is_some_and(|e| e.name.local == local_name!("a")) {
            return node.attr(local_name!("href")).map(String::from);
        }
        id = node.parent;
    }
    None
}

/// The quote fold (its `<details>`) whose "•••" is at `(x, y)` (points
/// within the email), if any. Only NightPost's own fold: an email's own
/// `<details>` stays shut, as Blitz runs none of the email's behaviour.
fn fold_at(doc: &BaseDocument, (x, y): (f32, f32)) -> Option<NodeId> {
    let mut id = Some(doc.hit(x, y)?.node_id);
    while let Some(node) = id.and_then(|i| doc.get_node(i)) {
        if node.element_data().is_some_and(|e| e.name.local == local_name!("summary")) {
            let parent = doc.get_node(node.parent?)?;
            let ours = parent.element_data().is_some_and(|e| e.name.local == local_name!("details"))
                && parent.attr(local_name!("class")).is_some_and(|c| c.split_whitespace().any(|c| c == nightpost_core::quotes::FOLD_CLASS));
            return ours.then_some(parent.id);
        }
        id = node.parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lay out and paint `html` at 400 points wide, as `show` would.
    fn body(html: &str) -> (Bodies, Body) {
        build(Bodies::new(), html, false)
    }

    fn build(mut b: Bodies, html: &str, remote: bool) -> (Bodies, Body) {
        let ctx = egui::Context::default();
        let key = Key { width_px: 400, scale_bits: 1.0f32.to_bits(), recolor: None, remote, pictures: 0 };
        let body = b.build(&ctx, 1, html, 400.0, 1.0, key).expect("Blitz draws it");
        (b, body)
    }

    /// A 300 × 200 PNG, as a web server would send it.
    fn photo() -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 40, 40, 255])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).expect("test PNG");
        out
    }

    #[test]
    fn draws_an_email_at_its_height() {
        let (_, b) = body("<p style='margin:0;height:300px'>Hello</p>");
        assert_eq!(b.size.x, 400.0);
        assert!((299.0..=320.0).contains(&b.size.y), "height {}", b.size.y);
        assert!(!b.tiles.is_empty() && !b.cut && !b.remote);
    }

    #[test]
    fn finds_links_and_selects_text() {
        let (_, mut b) = body("<p style='margin:0;font-size:20px'><a href='https://example.com/x'>Example link</a> and more words</p>");
        assert_eq!(link_at(&b.doc, (10.0, 10.0)).as_deref(), Some("https://example.com/x"));
        assert_eq!(link_at(&b.doc, (390.0, 200.0)), None, "below the text");
        let (node, offset) = b.doc.find_text_position(1.0, 10.0).expect("text at the start");
        b.doc.set_text_selection(node, offset, node, offset);
        assert!(b.doc.extend_text_selection_to_point(395.0, 10.0));
        let text = b.doc.get_selected_text().unwrap_or_default();
        assert!(text.starts_with("Example link and more"), "selected {text:?}");
    }

    /// The quote under a reply is folded behind "•••": a click there opens
    /// it and the email grows to fit; another shuts it and it shrinks back.
    /// Text elsewhere isn't the fold.
    #[test]
    fn a_quote_folds_and_opens_on_a_click() {
        let quote = "<p style='margin:0;height:40px'>earlier</p>".repeat(10);
        let html = format!(
            "<div style='margin:0;font-size:20px'>See you at 7.</div><div class='gmail_quote'><div class='gmail_attr'>On Fri, Alex wrote:</div><blockquote class='gmail_quote' style='margin:0'>{quote}</blockquote></div>"
        );
        let (_, mut b) = body(&html);
        let shut = b.size.y;
        assert!(shut < 150.0, "folded: {shut} high");
        assert_eq!(fold_at(&b.doc, (5.0, 10.0)), None, "the text above isn't the fold");
        // The "•••" sits under the first line.
        let fold = (20..120).find_map(|y| fold_at(&b.doc, (15.0, y as f32))).expect("the fold under the text");
        assert!(toggle_fold(&mut b, fold));
        assert!(b.size.y > shut + 390.0, "opened: {} after {shut}", b.size.y);
        assert!(b.dirty, "and painted again");
        assert!(toggle_fold(&mut b, fold));
        assert!((b.size.y - shut).abs() < 1.0, "shut again: {} after {shut}", b.size.y);
    }

    #[test]
    fn web_pictures_wait_for_load_images() {
        let fetched = Arc::new(AtomicU64::new(0));
        let f = fetched.clone();
        let bodies = Bodies::with_fetch(Arc::new(move |_| {
            f.fetch_add(1, Ordering::SeqCst);
            Ok(photo())
        }));
        let (bodies, b) = build(bodies, "<p>Hi</p><img src='https://pics.example/banner.png'>", false);
        assert!(b.remote && !b.key.remote, "the Load images note shows");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(fetched.load(Ordering::SeqCst), 0, "nothing fetched");
        assert!(bodies.pool.is_none(), "no fetcher threads started");
    }

    #[test]
    fn web_pictures_load_and_the_email_grows_to_fit() {
        let fetched = Arc::new(AtomicU64::new(0));
        let f = fetched.clone();
        let mut bodies = Bodies::with_fetch(Arc::new(move |url: &str| {
            assert_eq!(url, "https://pics.example/banner.png");
            f.fetch_add(1, Ordering::SeqCst);
            // Slower than the layout, as a real server is.
            std::thread::sleep(std::time::Duration::from_millis(300));
            Ok(photo())
        }));
        let key = Key { width_px: 400, scale_bits: 1.0f32.to_bits(), recolor: None, remote: true, pictures: 0 };
        let html = "<p style='margin:0'>Hi</p><img src='https://pics.example/banner.png' style='display:block'>";
        let b = bodies.build(&egui::Context::default(), 1, html, 400.0, 1.0, key).expect("Blitz draws it");
        let before = b.size.y;
        bodies.bodies.insert(1, b);
        for _ in 0..300 {
            if bodies.arrived.load(Ordering::SeqCst) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(bodies.arrived.load(Ordering::SeqCst) > 0, "the picture arrived");
        // The next frame lays it out again.
        bodies.take_arrivals();
        let b = bodies.bodies.get(&1).expect("still drawn");
        assert!(b.size.y >= before + 190.0, "grew from {before} to {} to fit the 200-pixel picture", b.size.y);
        assert!(b.dirty, "and will be painted again");
        assert_eq!(fetched.load(Ordering::SeqCst), 1, "fetched once");
    }

    /// A picture sent inside the email shows once it's fetched, with no
    /// web content allowed and nothing fetched from the web.
    #[test]
    fn pictures_inside_an_email_show_once_fetched() {
        use base64::Engine;
        let html = "<p style='margin:0'>Hi</p><img src='cid:Photo@Mac' style='display:block'>";
        let mut pics = Pictures::new();
        pics.insert("photo@mac".into(), format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(photo())));
        let mut bodies = Bodies::with_fetch(Arc::new(|url: &str| panic!("nothing is fetched from the web, but {url} was")));
        let key = |pictures| Key { width_px: 400, scale_bits: 1.0f32.to_bits(), recolor: None, remote: false, pictures };
        let ctx = egui::Context::default();
        let without = bodies.build(&ctx, 1, html, 400.0, 1.0, key(0)).expect("Blitz draws it").size.y;
        let with = bodies.build(&ctx, 1, &nightpost_core::inline_images::embed(html, &pics), 400.0, 1.0, key(1)).expect("Blitz draws it").size.y;
        assert!(with >= without + 190.0, "grew from {without} to {with} to fit the 200-pixel picture");
        assert!(bodies.pool.is_none(), "no fetcher threads started");
    }

    /// NightPost's own dark theme colours, near enough.
    fn dark_theme() -> Palette {
        use nightpost_core::theme::Rgba;
        Palette { bg: Rgba::new(30.0, 31.0, 34.0, 1.0), text: Rgba::new(230.0, 230.0, 232.0, 1.0), link: Rgba::new(100.0, 160.0, 255.0, 1.0) }
    }

    /// Lay out `html`, recoloured for a dark theme if `dark`.
    fn styled(html: &str, dark: bool) -> Body {
        let key = Key { width_px: 400, scale_bits: 1.0f32.to_bits(), recolor: dark.then(dark_theme), remote: false, pictures: 0 };
        Bodies::new().build(&egui::Context::default(), 1, html, 400.0, 1.0, key).expect("Blitz draws it")
    }

    /// The background and text colours Blitz paints `selector` with, as hex.
    fn colours(b: &Body, selector: &str) -> (String, String) {
        let id = b.doc.query_selector(selector).ok().flatten().expect("element found");
        let s = b.doc.get_node(id).and_then(|n| n.primary_styles()).expect("styled");
        let current = s.clone_color();
        let bg = blitz_dark::rgba(&s.get_background().background_color.resolve_to_absolute(&current));
        (bg.to_hex(), blitz_dark::rgba(&current).to_hex())
    }

    #[test]
    fn a_white_email_takes_the_dark_theme() {
        let html = "<div id=x style='background:#fff;color:#000'>Hello</div>";
        assert_eq!(colours(&styled(html, false), "#x"), ("#ffffff".into(), "#000000".into()), "as designed with it off");
        let (bg, text) = colours(&styled(html, true), "#x");
        // Black has no hue, so it becomes a grey as light as the theme's text.
        assert_eq!((bg.as_str(), text.as_str()), ("#1e1f22", "#e7e7e7"), "the theme's background, light text");
    }

    #[test]
    fn text_with_no_colour_of_its_own_turns_light() {
        let (_, text) = colours(&styled("<p id=p>Hello</p>", true), "#p");
        assert_eq!(text, "#e6e6e8", "the theme's own text colour");
    }

    #[test]
    fn an_emails_important_colours_are_still_recoloured() {
        let html = "<style>p{color:#000 !important;background:#fff !important}</style><p id=p>Hello</p>";
        assert_eq!(colours(&styled(html, true), "#p"), ("#1e1f22".into(), "#e7e7e7".into()));
    }

    #[test]
    fn coloured_buttons_keep_their_look() {
        let html = "<a id=b href='https://example.com' style='background:#0066cc;color:#fff'>Buy</a>";
        assert_eq!(colours(&styled(html, true), "#b"), ("#0066cc".into(), "#ffffff".into()));
    }

    #[test]
    fn pictures_and_what_lies_behind_them_keep_their_look() {
        let html = "<img id=i style='background:#fff' alt=''>\
                    <div id=g style='background:#fff linear-gradient(#fff, #eee)'>On a picture</div>";
        let b = styled(html, true);
        assert_eq!(colours(&b, "#i").0, "#ffffff", "a picture");
        assert_eq!(colours(&b, "#g").0, "#ffffff", "behind a background picture");
    }

    #[test]
    fn cuts_very_long_emails() {
        let (_, b) = body("<div style='height:50000px'>Long</div>");
        assert!(b.cut);
        assert!(b.size.y <= MAX_HEIGHT);
    }
}
