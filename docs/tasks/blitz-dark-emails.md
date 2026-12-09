# Task: match emails to a dark theme in Blitz

**Priority: normal.** Written 2026-12-09. Blitz is experimental and Linux-only, so nothing here is urgent.

A brief for Claude Code to carry out. Read [AGENTS.md](../../AGENTS.md) and [docs/architecture.md](../architecture.md) first. Where this brief and AGENTS.md disagree, AGENTS.md wins. Line numbers were right on 2026-12-09 and may have moved: find code by name (rule 6).

## The problem

With a dark theme and **Match emails to a dark theme** on, WebKit recolours each email: pale backgrounds take the theme's background, dark text turns light, coloured banners, buttons and pictures keep their look. Blitz ignores that preference. It always draws the email with dark text on white "paper" (`page_html` and `PAPER_PAD` in `crates/nightpost/src/app/blitz_body.rs`; `Key` has `dark` but no `dark_emails`). In a dark theme that's a bright white slab in a dark window.

## How WebKit does it now

`SCRIPT` in `crates/nightpost/src/mail_view.rs` (the `recolor` function) runs in each email frame once it loads. For every element except `IMG`, `SVG`, `VIDEO`, `PICTURE` and `CANVAS` it reads the computed style, then sets inline `!important` colours:

- **Background:** only when opaque and with no background picture. Lightness above 0.85 becomes the theme's background colour; 0.5–0.85 keeps its hue at 60% saturation and maps onto theme background … mid grey. Anything darker is left alone.
- **Text:** lightness below 0.5 maps onto theme text … grey 0.6, keeping hue. Lighter text is left alone.
- **Border:** lightness above 0.6 is darkened, keeping hue.

It reads everything first and writes afterwards, so the page lays out once.

## What Blitz offers

Blitz runs no JavaScript, but we hold the document in Rust, which is better: the same rules can run on Stylo's computed styles directly. Checked in `blitz-dom` 0.3.0-beta.4:

- `BaseDocument::visit` walks the tree; `Node::primary_styles()` gives computed values (`clone_color()`, `clone_background_color().resolve_to_absolute(&current)`, `get_background().background_image`, border colours), which is how `blitz-paint` reads them itself (`render.rs`, `text.rs`).
- `doc.mutate().set_attribute(id, qual_name!("style"), …)` reparses the style attribute (`flush_style_attribute`), so `!important` works and beats an email's own `!important` rules, as WebKit's `setProperty(…, 'important')` does. (`BaseDocument::set_style_property` adds declarations as `Importance::Normal`, so an email's `!important` colours would win: don't use it.)
- `doc.resolve(0.0)` afterwards restyles and lays out again.

Two other routes were considered and set aside:

- **Wrapping the paint output.** `blitz_paint::paint_scene` takes any `anyrender::PaintScene`, so a wrapper could recolour each `fill`, `stroke` and `draw_glyphs` on the way through, with no second layout. But at that level a fill is just a shape: a border, an underline or a list bullet look like backgrounds, so dark underlines would stay dark on a now-dark background. It can't match WebKit.
- **`ColorScheme::Dark` on the viewport.** That only helps emails that ship their own `@media (prefers-color-scheme: dark)` styles, and Blitz has open bugs here (DioxusLabs/blitz#1077, `<meta name="color-scheme">` is ignored; #1078, the canvas and default text ignore the root's colour scheme). Worth doing later, not instead.

## Plan

1. **Move the colour rules into `nightpost-core`**, as a new `email_dark.rs` with no egui: `struct Palette { bg, text }` and pure functions `background(rgba) -> Option<rgba>`, `text(rgba) -> Option<rgba>`, `border(rgba) -> Option<rgba>`, ported from the JS with the same thresholds and the same why-comments. Unit tests pin the cases: white becomes the theme background, black becomes the theme text, a saturated brand blue is untouched, a pale yellow keeps its hue, transparent is untouched. The JS stays as it is (WebKit needs it in the page); each file's comment points at the other, so a change to one gets made to both.
2. **Recolour in `blitz_body.rs`** (new `fn recolor(doc: &mut BaseDocument, palette: &Palette)`, under 100 lines):
   - after `layout()`, collect `(node, declarations)` for every element that isn't `img`, `svg`, `video`, `picture` or `canvas`, from `primary_styles()`, using step 1's rules; then append them to each node's `style` attribute with `!important` through one `doc.mutate()`; then `doc.resolve(0.0)`, before the height is measured.
   - remember which nodes were done, and run it again in `relayout()` for the rest: a web style sheet or font arriving late can restyle nodes the first pass saw as fine.
   - wrap it in the same `catch_unwind` as layout: if it fails, the email falls back to text as now.
3. **Plumb the preference.** `Bodies` gets `dark_emails` (from `App::dark_emails`, as `reader.rs` passes it to `mail_view::Page`) and `Key` gets `recolor: bool`, so turning the preference on or off redraws. With it on in a dark theme: `page_html` sets `html{background:<theme bg>;color:<theme text>}`, and `paper` is false (no white card, no `PAPER_PAD`). With it off, or in a light theme: as now.
4. **Selection colour.** Blitz paints its own selection highlight. Check it is still readable on a dark background in the screenshot; if not, set `::selection` in `page_html` (supported per DioxusLabs/blitz#1050, check that it's in 0.3.0-beta.4 before relying on it).
5. **Tests** (test first, rule 9), offscreen in `blitz_body.rs`:
   - a white email with black text, dark theme, `dark_emails` on: the pixel under the text area is near the theme background, not white; with it off, white.
   - a `<td bgcolor="#0066cc">` button keeps its blue.
   - an email whose stylesheet says `color:#000 !important` still comes out light.
   - an `<img>` is not recoloured.
   - toggling the preference changes `Key` and redraws.
   - Save screenshots with `NIGHTPOST_SHOTS` and show Tim side by side with WebKit (rule 8). Blitz is Linux-only: build and run on the Fedora VM; the Mac build only proves it compiles.
6. **Docs, same commit:** README's Blitz paragraph ("in a dark theme it's shown on white" becomes "recoloured to match, like WebKit, unless **Match emails to a dark theme** is off"); `docs/manual/reading.md` if it mentions Blitz's white paper.

Cost: one extra style pass and layout per email in a dark theme, once per width and theme (bodies are cached). Measure the first-open time on the VM with a long newsletter before and after, and say the numbers.

## Sharing it with Blitz

Yes, there's something worth offering, and nothing upstream does it yet (searched issues and PRs on 2026-12-09 for dark, color-scheme, forced, invert, colour filter, auto dark: no match). Blitz is MIT/Apache and NightPost GPL-3.0, but the code is Tim's, so he can contribute his own work under Blitz's licence. Copying anyone else's GPL code in would not be allowed.

Blitz's own `AGENTS.md` shapes how:

- **Ask first.** It's a feature, not a bug fix: open an issue (or ask in #native on the Dioxus Discord) describing the use case: HTML email in a dark-themed app, as every mail client does it, and as Chromium's "Auto Dark Mode" does for web pages. Point at #1077/#1078 as related.
- **Propose a paint-time hook, not our DOM pass.** Their rules say to avoid whole-tree passes in `resolve()`. The clean general version is an opt-in colour filter in `blitz-paint` that is told *what* it's painting, e.g. `trait ColorFilter { fn filter(&self, c: Color, role: Role) -> Color }` with `Role::{Background, Text, Border, Decoration, Shadow}`, applied where `render.rs`/`text.rs` already resolve each colour, and never to images. That fixes the "a fill is just a shape" problem above, costs no extra layout, and our `email_dark` rules become one implementation of it. The NightPost DOM approach is the working proof that the rules give good results.
- **Their PR rules:** one feature per PR; a short, human-written description in plain prose; no `Co-Authored-By: Claude` trailer (different from NightPost's own commits); run their CI checks (fmt, clippy with `-D warnings`, `cargo test --workspace`, WPT not worse); tests in `tests/blitz-tests`.
- **Optional extra:** fixing #1077/#1078 would help every email that ships its own dark styles. Someone else filed them and they're still open; ask in the issue before starting.
- **Once it's merged and released,** switch NightPost to the hook in its own change (a Blitz version bump is a pre-release bump: Tim's say-so and an exact pin, AGENTS.md section 6) and drop the DOM pass.

Nothing goes to GitHub (issue, fork, PR, comment) without Tim's say-so (rule 1). It would be under his `falklandtim` account.

## For Tim to decide

1. Go ahead with the NightPost change (steps 1–6)?
2. Open the upstream issue proposing the colour-filter hook, and if they're keen, write the PR?
