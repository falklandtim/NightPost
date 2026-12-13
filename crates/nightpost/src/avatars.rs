//! Sender pictures, like Canary's: a person's photo from Contacts, else the
//! company's logo, else the coloured letter.
//!
//! Finding logos is shared with the iPhone, in
//! `nightpost_core::sender_logo`; this file adds the Mac's Contacts photos
//! and draws the pictures in egui and the web view.

use std::path::Path;

pub use nightpost_core::sender_logo::{cache_dir, Picture};
use nightpost_core::sender_logo::{domain_of, find_logo, is_reserved, normalize};

/// The picture for a sender, or `None` for the letter.
pub fn find(email: &str, cache: &Path) -> Option<Picture> {
    let domain = domain_of(email)?;
    if is_reserved(&domain) {
        return None;
    }
    if let Some(png) = crate::contacts::photo(email).and_then(|b| normalize(&b, true)) {
        return Some(Picture { png, fill: true });
    }
    find_logo(email, cache)
}

/// The UI's side: pictures by address, as textures for egui and data URIs
/// for the web view. Missing ones are requested from the worker once.
pub struct Faces {
    ctx: eframe::egui::Context,
    tx: crossbeam_channel::Sender<String>,
    map: std::cell::RefCell<std::collections::HashMap<String, Face>>,
    /// Preferences → Appearance → Show sender logos and photos.
    pub enabled: std::cell::Cell<bool>,
}

enum Face {
    Pending,
    Letter,
    Ready { texture: eframe::egui::TextureHandle, fill: bool, uri: String },
}

impl Faces {
    pub fn new(ctx: &eframe::egui::Context, tx: crossbeam_channel::Sender<String>) -> Self {
        Self { ctx: ctx.clone(), tx, map: Default::default(), enabled: std::cell::Cell::new(true) }
    }

    fn lookup<T>(&self, email: &str, f: impl FnOnce(&Face) -> Option<T>) -> Option<T> {
        if !self.enabled.get() || email.is_empty() {
            return None;
        }
        let key = email.trim().to_ascii_lowercase();
        let mut map = self.map.borrow_mut();
        match map.get(&key) {
            Some(face) => f(face),
            None => {
                map.insert(key.clone(), Face::Pending);
                let _ = self.tx.send(key);
                None
            }
        }
    }

    /// The texture for a sender, and whether it fills the circle.
    pub fn texture(&self, email: &str) -> Option<(eframe::egui::TextureId, bool)> {
        self.lookup(email, |f| match f {
            Face::Ready { texture, fill, .. } => Some((texture.id(), *fill)),
            _ => None,
        })
    }

    /// The picture as a `data:` URI for the web view.
    pub fn data_uri(&self, email: &str) -> Option<(String, bool)> {
        self.lookup(email, |f| match f {
            Face::Ready { uri, fill, .. } => Some((uri.clone(), *fill)),
            _ => None,
        })
    }

    /// A picture arrived from the worker.
    pub fn insert(&self, email: String, pic: Option<Picture>) {
        use base64::Engine;
        let face = pic
            .and_then(|p| {
                let img = image::load_from_memory(&p.png).ok()?.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let color = eframe::egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                let texture = self.ctx.load_texture(format!("avatar:{email}"), color, eframe::egui::TextureOptions::LINEAR);
                let uri = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&p.png));
                Some(Face::Ready { texture, fill: p.fill, uri })
            })
            .unwrap_or(Face::Letter);
        self.map.borrow_mut().insert(email, face);
    }

    /// Forget everything (e.g. after turning pictures back on).
    pub fn clear(&self) {
        self.map.borrow_mut().clear();
    }

    /// Draw a sender's picture, or their letter while there's none.
    pub fn paint(&self, painter: &eframe::egui::Painter, center: eframe::egui::Pos2, name: &str, email: &str, size: f32) {
        use eframe::egui;
        let Some((tex, fill)) = self.texture(email) else {
            crate::style::paint_avatar(painter, center, name, email, size);
            return;
        };
        let rect = egui::Rect::from_center_size(center, egui::vec2(size, size));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        if fill {
            painter.add(egui::epaint::RectShape::filled(rect, size / 2.0, egui::Color32::WHITE).with_texture(tex, uv));
        } else {
            // Site icons sit on a white disc, like Canary's.
            painter.circle(center, size / 2.0, egui::Color32::WHITE, egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(18)));
            painter.image(tex, rect.shrink(size * 0.2), uv, egui::Color32::WHITE);
        }
    }

    pub fn show(&self, ui: &mut eframe::egui::Ui, name: &str, email: &str, size: f32) {
        let (rect, _) = ui.allocate_exact_size(eframe::egui::vec2(size, size), eframe::egui::Sense::hover());
        self.paint(ui.painter(), rect.center(), name, email, size);
    }
}

