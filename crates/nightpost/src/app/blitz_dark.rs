//! Recolouring an email drawn by Blitz to match a dark theme ("Match emails
//! to a dark theme" in Preferences → Appearance), as the WebKit view does.
//!
//! Blitz runs no JavaScript, so the WebKit view's script can't run here.
//! Instead, once Blitz has worked out each element's colours (Stylo's
//! computed styles), [`recolor`] reads them, picks new ones with
//! `nightpost_core::email_dark`, and writes them into each element's
//! `style` attribute as `!important`, which beats the email's own
//! `!important` rules, as the script's `setProperty(…, 'important')` does.
//! (`BaseDocument::set_style_property` would add them as normal
//! declarations, which an email's `!important` colours would beat.)
//!
//! It reads everything first, then writes, so the email is laid out once
//! more, not once per element.

use blitz_dom::util::ToColorColor;
use blitz_dom::{local_name, ns, BaseDocument, Node, NodeId, QualName};
use nightpost_core::email_dark::Palette;
use nightpost_core::theme::Rgba;
use std::collections::HashSet;

/// Recolour every element of `doc` not yet in `done`, add the ones changed
/// to `done`, and lay the email out again. Returns whether anything changed.
///
/// `done` lets this run again after a style sheet or font arrives late
/// (`relayout`): elements it changed keep their colours, and only the rest
/// are looked at, so nothing is recoloured twice.
pub(super) fn recolor(doc: &mut BaseDocument, palette: &Palette, done: &mut HashSet<NodeId>) -> bool {
    let mut todo: Vec<(NodeId, String)> = Vec::new();
    doc.visit(|id, node| {
        if done.contains(&id) || !node.is_element() || is_picture(node) {
            return;
        }
        let Some(css) = new_colours(node, palette) else { return };
        let old = node.attr(local_name!("style")).unwrap_or_default();
        todo.push((id, format!("{old};{css}")));
    });
    if todo.is_empty() {
        return false;
    }
    let mut m = doc.mutate();
    for (id, css) in todo {
        m.set_attribute(id, QualName::new(None, ns!(), local_name!("style")), &css);
        done.insert(id);
    }
    // Dropping the mutator applies the changes.
    drop(m);
    doc.resolve(0.0);
    true
}

/// Pictures keep their look, as in the WebKit view.
fn is_picture(node: &Node) -> bool {
    [local_name!("img"), local_name!("svg"), local_name!("video"), local_name!("picture"), local_name!("canvas")]
        .iter()
        .any(|tag| node.data.is_element_with_tag_name(tag))
}

/// The `!important` declarations that recolour `node`, or `None` if it
/// keeps its colours.
fn new_colours(node: &Node, palette: &Palette) -> Option<String> {
    let style = node.primary_styles()?;
    let current = style.clone_color();
    let mut css = String::new();
    let bg = style.get_background();
    // Stylo's pictures print as CSS, so "none" is no picture. Behind a
    // picture the background stays, as in the WebKit view: darkening it
    // could hide text drawn for a light picture.
    let picture = bg.background_image.0.iter().any(|i| format!("{i:?}") != "none");
    if !picture {
        if let Some(c) = palette.background(rgba(&bg.background_color.resolve_to_absolute(&current))) {
            push(&mut css, "background-color", c);
        }
    }
    if let Some(c) = palette.text(rgba(&current)) {
        push(&mut css, "color", c);
    }
    // As the WebKit view does, the top border stands for them all.
    let border = style.get_border();
    if !border.border_top_style.none_or_hidden() {
        if let Some(c) = palette.border(rgba(&border.border_top_color.resolve_to_absolute(&current))) {
            push(&mut css, "border-color", c);
        }
    }
    (!css.is_empty()).then_some(css)
}

/// A Stylo colour as sRGB (0–255, alpha 0–1). Tests use it too.
pub(super) fn rgba(c: &impl ToColorColor) -> Rgba {
    let [r, g, b, a] = c.as_color_color().components;
    Rgba::new(r * 255.0, g * 255.0, b * 255.0, a)
}

fn push(css: &mut String, property: &str, c: Rgba) {
    let [r, g, b, _] = c.to_u8();
    css.push_str(&format!("{property}:rgba({r},{g},{b},{:.3}) !important;", c.a.clamp(0.0, 1.0)));
}
