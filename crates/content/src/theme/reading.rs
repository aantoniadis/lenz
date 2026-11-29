//! Reading colours derived from a theme: Markdown callouts, highlights and removed text, picked by hue from the
//! palette so every theme gets fitting ones. Shared by Lenz's Markdown Preview and the code reader.

use super::{Palette, contrast, luminance, mix};

/// `color` moved toward `toward` until it reads on `bg` at `least` to one (WCAG contrast).
pub fn readable(color: u32, bg: u32, toward: u32, least: f32) -> u32 {
    (0..=10).map(|k| mix(color, toward, k as f32 * 0.1)).find(|c| contrast(*c, bg) >= least).unwrap_or(toward)
}

/// The colours prose is read in, in both frontends and both apps: neutrals of the theme's page and text, so a
/// document reads the same in every theme, and one hue in running text, the link's. Body text reads at 7:1 or
/// better on the page, and every other text colour at 4.5:1 or better on the surface it sits on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadingColors {
    pub text: u32,
    pub heading: u32,
    /// Secondary text: labels, captions, list markers.
    pub muted: u32,
    /// Marks that are not read: guides, a table's inner rules.
    pub faint: u32,
    pub rule: u32,
    pub rule_strong: u32,
    /// Every link, internal or external.
    pub link: u32,
    /// Inline code, tags: a chip and its text.
    pub chip_bg: u32,
    pub chip_fg: u32,
    /// A code block's box and its edge.
    pub block_bg: u32,
    pub block_border: u32,
    /// A callout's panel and its edge.
    pub callout_bg: u32,
    pub callout_border: u32,
    pub highlight: u32,
}

impl ReadingColors {
    pub fn new(p: &Palette) -> Self {
        let dark = luminance(p.bg) < 0.5;
        let ink = if dark { 0xffffff } else { 0x000000 };
        // Dim themes are lifted; near-black on white is softened a little, never below 7:1.
        // (measured on a callout's panel, the least contrasting surface body text sits on).
        let start = if dark { mix(p.fg, ink, 0.15) } else { mix(p.fg, p.bg, 0.12) };
        let text = (0..=10).map(|k| mix(start, ink, k as f32 * 0.1)).find(|c| contrast(*c, mix(p.bg, *c, 0.045)) >= 7.).unwrap_or(ink);
        let chip_bg = mix(p.bg, text, 0.10);
        Self {
            text,
            heading: if dark { mix(text, ink, 0.5) } else { readable(p.fg, p.bg, ink, 7.) },
            muted: readable(mix(text, p.bg, 0.3), p.bg, text, 4.5),
            faint: mix(text, p.bg, 0.6),
            rule: mix(p.bg, text, 0.14),
            rule_strong: mix(p.bg, text, 0.35),
            link: readable(p.syntax.link, chip_bg, text, 4.5),
            chip_bg,
            chip_fg: readable(if dark { mix(text, ink, 0.35) } else { text }, chip_bg, ink, 7.),
            block_bg: if dark { mix(p.bg, 0x000000, 0.14) } else { mix(p.bg, text, 0.035) },
            block_border: mix(p.bg, text, 0.10),
            callout_bg: mix(p.bg, text, 0.045),
            callout_border: mix(p.bg, text, 0.11),
            // The strongest amber wash the body text still reads on at 7:1.
            highlight: [0.35, 0.3, 0.25, 0.2, 0.15, 0.1].into_iter().map(|k| mix(p.bg, amber(p), k)).find(|bg| contrast(text, *bg) >= 7.).unwrap_or_else(|| mix(p.bg, amber(p), 0.1)),
        }
    }

    /// A callout title's colour: its kind's, made readable on the callout's panel.
    pub fn callout_title(&self, p: &Palette, kind: crate::markdown::CalloutKind) -> u32 {
        readable(callout_color(p, kind), self.callout_bg, self.text, 4.5)
    }
}

/// Hue in degrees and saturation (0–1) of `0xRRGGBB`.
fn hue_saturation(c: u32) -> (f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|s| ((c >> s) & 0xff) as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0. {
        return (0., 0.);
    }
    let h = if max == r { ((g - b) / d).rem_euclid(6.) } else if max == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
    let l = (max + min) / 2.;
    (h * 60., d / (1. - (2. * l - 1.).abs()))
}

/// The most saturated-enough palette colour closest to `hue` (degrees).
pub fn nearest_hue(p: &Palette, hue: f32) -> u32 {
    let s = &p.syntax;
    let candidates = [s.function, s.string, s.number, s.keyword, s.constant, p.accent, p.error, p.status[0], p.status[1], p.status[2]];
    let distance = |c: u32| {
        let (h, sat) = hue_saturation(c);
        let d = (h - hue).abs() % 360.;
        let d = d.min(360. - d);
        if sat < 0.25 { d + 180. } else { d }
    };
    candidates.into_iter().min_by(|a, b| distance(*a).total_cmp(&distance(*b))).unwrap_or(p.accent)
}

/// A Markdown callout's colour: the theme colour nearest each kind's usual hue (blue notes, green tips, orange
/// warnings, red dangers, purple examples, muted quotes).
pub fn callout_color(p: &Palette, kind: crate::markdown::CalloutKind) -> u32 {
    use crate::markdown::CalloutKind::*;
    let hue = match kind {
        Note | Info | Todo => 215.,
        Abstract | Question => 190.,
        Tip | Success => 120.,
        Warning => 30.,
        Failure | Danger | Bug => 0.,
        Example => 275.,
        Quote => return p.dim,
    };
    nearest_hue(p, hue)
}

pub fn callout_icon(kind: crate::markdown::CalloutKind) -> &'static str {
    use crate::markdown::CalloutKind::*;
    match kind {
        Note | Info => "ⓘ",
        Abstract => "☰",
        Todo => "☑",
        Tip => "✦",
        Success => "✓",
        Question => "?",
        Warning => "⚠",
        Failure => "✗",
        Danger => "⚡",
        Bug => "✱",
        Example => "≡",
        Quote => "❝",
    }
}

/// Removed text in the Markdown Preview: the theme's deleted colour, or its nearest red where deletions are grey
/// (Darcula and Light grey them, as IntelliJ does).
pub fn removed_color(p: &Palette) -> u32 {
    if hue_saturation(p.status[1]).1 < 0.25 { nearest_hue(p, 0.) } else { p.status[1] }
}

/// The background of Markdown `==highlights==`: the theme's amber, or a standard amber when it has none (a red
/// highlight would read as a removal).
pub fn highlight_bg(p: &Palette) -> u32 {
    mix(p.bg, amber(p), 0.35)
}

fn amber(p: &Palette) -> u32 {
    let near = nearest_hue(p, 45.);
    let (hue, saturation) = hue_saturation(near);
    if saturation >= 0.25 && (25. ..75.).contains(&hue) { near } else { 0xF2C94C }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARCULA, LIGHT};

    #[test]
    fn reading_colours_keep_their_contrast_in_every_built_in_theme() {
        use crate::markdown::CalloutKind::*;
        for entry in crate::theme::builtin_entries() {
            let p = crate::theme::builtin(&entry.id).expect("a built-in theme");
            let c = ReadingColors::new(p);
            let at_least = |name: &str, fg: u32, bg: u32, least: f32| {
                assert!(contrast(fg, bg) >= least, "{}: {name} {fg:06x} on {bg:06x} is {:.2}, under {least}", entry.id, contrast(fg, bg));
            };
            at_least("text", c.text, p.bg, 7.);
            at_least("heading", c.heading, p.bg, 7.);
            // Text also sits on a callout's panel and, highlighted, on the highlight.
            at_least("text on a callout", c.text, c.callout_bg, 7.);
            at_least("text on a highlight", c.text, c.highlight, 4.5);
            assert_ne!(c.highlight, p.bg, "{}: a highlight shows", entry.id);
            at_least("muted", c.muted, p.bg, 4.5);
            at_least("link", c.link, p.bg, 4.5);
            at_least("link in a table or callout", c.link, c.callout_bg, 4.5);
            at_least("inline code", c.chip_fg, c.chip_bg, 7.);
            for kind in [Note, Abstract, Tip, Warning, Danger, Example, Quote] {
                at_least("callout title", c.callout_title(p, kind), c.callout_bg, 4.5);
            }
            assert_ne!(c.block_bg, p.bg, "{}: a code block stands off the page", entry.id);
            assert_ne!(c.chip_bg, p.bg);
        }
    }

    #[test]
    fn extras_colours_follow_the_hue_of_each_kind() {
        use crate::markdown::CalloutKind;
        for p in [&DARCULA, &LIGHT] {
            assert_ne!(callout_color(p, CalloutKind::Warning), callout_color(p, CalloutKind::Note));
            assert_eq!(callout_color(p, CalloutKind::Quote), p.dim);
            assert_ne!(highlight_bg(p), p.bg);
            let (hue, _) = hue_saturation(highlight_bg(p));
            assert!((25. ..75.).contains(&hue), "highlights are amber, never red like a removal: {:x}", highlight_bg(p));
            assert_eq!(callout_icon(CalloutKind::Warning), "⚠");
            let (hue, saturation) = hue_saturation(removed_color(p));
            assert!(saturation > 0.25 && !(30. ..330.).contains(&hue), "removed text is red even where the theme greys deletions: {:x}", removed_color(p));
        }
    }
}
