//! Recolouring an email to match a dark theme ("Match emails to a dark
//! theme" in Preferences → Appearance).
//!
//! Light backgrounds are darkened and dark text lightened, keeping each
//! colour's hue, so a white email takes the theme's background with light
//! text, coloured bands and buttons keep their colour, and anything already
//! dark is left alone. Pictures are never recoloured: that's the caller's
//! job, as only it knows which element is a picture.
//!
//! The Blitz engine (`blitz_body.rs`) uses these rules. The WebKit view runs
//! the same rules as JavaScript (`recolor` in `SCRIPT`, `mail_view.rs`),
//! since it has to happen inside the page: change one, change both.

use crate::theme::Rgba;

/// The theme an email is recoloured to match.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The theme's background colour: white in an email becomes this.
    pub bg: Rgba,
    /// The theme's text colour: black in an email becomes this.
    pub text: Rgba,
    /// The theme's link colour, for links that set no colour of their own.
    pub link: Rgba,
}

impl Palette {
    /// The CSS that starts an email off in the theme's colours, before it's
    /// recoloured: the same as the WebKit view's (`mail_view.rs`).
    pub fn page_css(&self) -> String {
        format!(
            ":root{{color-scheme:dark;}} html{{background:{};}} body{{color:{};}} a{{color:{};}}",
            self.bg.to_hex(),
            self.text.to_hex(),
            self.link.to_hex()
        )
    }
}

impl Palette {
    /// A background colour (`a` > 0, no background picture) recoloured, or
    /// `None` to leave it as it is.
    pub fn background(&self, c: Rgba) -> Option<Rgba> {
        if c.a <= 0.0 {
            return None;
        }
        let (th, ts, bg_l) = self.bg.to_hsl();
        let (h, s, l) = c.to_hsl();
        // Light (L 0.5–1) maps onto theme background … mid grey; white is
        // the theme's own.
        let new_l = bg_l + (1.0 - l) * (0.5 - bg_l) / 0.5;
        if l > 0.85 {
            // Near-white (white, cream, pale grey) becomes the theme's own
            // background, a touch lighter the less white it was.
            Some(Rgba::from_hsl(th, ts, new_l, c.a))
        } else if l > 0.5 {
            // Paler colours keep their hue, a little less vivid.
            Some(Rgba::from_hsl(h, s * 0.6, new_l, c.a))
        } else {
            None
        }
    }

    /// A text colour recoloured, or `None` to leave it as it is.
    pub fn text(&self, c: Rgba) -> Option<Rgba> {
        let (h, s, l) = c.to_hsl();
        if c.a <= 0.0 || l >= 0.5 {
            return None;
        }
        // Dark (L 0–0.5) maps onto theme text … grey 0.6; black is the
        // theme's text.
        let text_l = self.text.to_hsl().2;
        Some(Rgba::from_hsl(h, s, text_l - l * (text_l - 0.6) / 0.5, c.a))
    }

    /// A border colour (on a border that's drawn) recoloured, or `None`.
    pub fn border(&self, c: Rgba) -> Option<Rgba> {
        let (h, s, l) = c.to_hsl();
        if c.a <= 0.0 || l <= 0.6 {
            return None;
        }
        // Light borders (L 0.6–1) map just above the background, so table
        // rules still show without glowing.
        let bg_l = self.bg.to_hsl().2;
        Some(Rgba::from_hsl(h, s * 0.8, bg_l + (1.0 - l) * (0.6 - bg_l) / 0.4 + 0.08, c.a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NightPost's own dark theme colours, near enough.
    fn dark() -> Palette {
        Palette { bg: Rgba::new(30.0, 31.0, 34.0, 1.0), text: Rgba::new(230.0, 230.0, 232.0, 1.0), link: Rgba::new(100.0, 160.0, 255.0, 1.0) }
    }

    fn rgb(r: f32, g: f32, b: f32) -> Rgba {
        Rgba::new(r, g, b, 1.0)
    }

    fn close(a: Rgba, b: Rgba) -> bool {
        (a.r - b.r).abs() < 2.0 && (a.g - b.g).abs() < 2.0 && (a.b - b.b).abs() < 2.0 && (a.a - b.a).abs() < 0.01
    }

    #[test]
    fn white_takes_the_theme_background() {
        let p = dark();
        let got = p.background(rgb(255.0, 255.0, 255.0)).expect("recoloured");
        assert!(close(got, p.bg), "{got:?}");
    }

    #[test]
    fn cream_and_pale_grey_go_dark_too() {
        let p = dark();
        for c in [rgb(250.0, 246.0, 235.0), rgb(242.0, 242.0, 242.0)] {
            let got = p.background(c).expect("recoloured");
            assert!(got.luma() < 0.06, "{c:?} became {got:?}");
        }
    }

    #[test]
    fn a_pale_colour_keeps_its_hue() {
        // Pale yellow (a highlighted panel).
        let got = dark().background(rgb(255.0, 243.0, 176.0)).expect("recoloured");
        assert!(got.luma() < 0.25, "darkened: {got:?}");
        assert!(got.r > got.b && got.g > got.b, "still yellowish: {got:?}");
    }

    #[test]
    fn brand_colours_and_dark_backgrounds_stay() {
        let p = dark();
        assert_eq!(p.background(rgb(0.0, 102.0, 204.0)), None, "a blue button");
        assert_eq!(p.background(rgb(20.0, 20.0, 20.0)), None, "already dark");
    }

    #[test]
    fn black_text_takes_the_theme_text() {
        let p = dark();
        let got = p.text(rgb(0.0, 0.0, 0.0)).expect("recoloured");
        assert!(close(got, p.text), "{got:?}");
    }

    #[test]
    fn dark_coloured_text_lightens_and_keeps_its_hue() {
        let got = dark().text(rgb(0.0, 0.0, 139.0)).expect("dark blue recoloured");
        assert!(got.contrast(dark().bg) >= 4.5, "readable on the theme background: {got:?}");
        assert!(got.b > got.r, "still blue: {got:?}");
    }

    #[test]
    fn light_text_stays() {
        assert_eq!(dark().text(rgb(255.0, 255.0, 255.0)), None, "white text on a coloured band");
    }

    #[test]
    fn transparency_is_kept() {
        let got = dark().background(Rgba::new(255.0, 255.0, 255.0, 0.5)).expect("recoloured");
        assert!((got.a - 0.5).abs() < 0.01);
    }

    #[test]
    fn light_borders_darken_and_dark_ones_stay() {
        let p = dark();
        let got = p.border(rgb(221.0, 221.0, 221.0)).expect("pale grey border recoloured");
        assert!(got.luma() < 0.2 && got.luma() > p.bg.luma(), "darker than before, lighter than the background: {got:?}");
        assert_eq!(p.border(rgb(51.0, 51.0, 51.0)), None);
    }
}
