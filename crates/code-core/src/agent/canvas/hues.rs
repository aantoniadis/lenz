//! A canvas's colours, worked out of the theme's own by one rule for every theme: a ground of its own, so that the canvas
//! does not blend with the code beside it, and five colours for lines that anyone can tell apart there.
use std::cell::RefCell;
use std::collections::HashMap;

use lenz_content::highlight::Capture;
use lenz_content::theme::{Palette, contrast, mix};

use super::chart::Tone;
use super::lines::HUES;

/// How far apart two colours of lines are, at the least, in hundredths of OKLab's lightness.
const APART: f64 = 11.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hues {
    pub ground: u32,
    /// Text, and the rings of the stops.
    pub ink: u32,
    /// An open stop's card and the buttons.
    pub raised: u32,
    pub edge: u32,
    /// Text that stands back, and the line of an end of its own.
    pub soft: u32,
    /// The lines, by [`super::lines::Lane::hue`].
    pub line: [u32; HUES],
    /// As text: what changed since.
    pub yellow: u32,
    /// The ground of the stop's own line in a snippet, on the editor's.
    pub lit: u32,
}

/// The colours of a canvas in one theme, worked out once for it.
pub struct Inks { pub p: Palette, pub h: Hues, spans: RefCell<HashMap<(Capture, u32), u32>> }

impl Inks {
    pub fn new(p: &Palette) -> Inks { Inks { p: *p, h: hues(p), spans: RefCell::default() } }

    pub fn tone(&self, tone: Tone) -> u32 {
        let h = &self.h;
        match tone { Tone::Ink => h.ink, Tone::Soft => h.soft, Tone::Ground => h.ground, Tone::Yellow => h.yellow, Tone::Code => self.p.fg, Tone::Number => legible(self.p.num_fg, self.p.bg, self.p.fg, 3.2) }
    }

    /// A tone as it reads on `ground`, where that is not the canvas's own. The ground's own tone stands on ink.
    pub fn on(&self, tone: Tone, ground: u32) -> u32 { if matches!(tone, Tone::Number | Tone::Ground) { self.tone(tone) } else { legible(self.tone(tone), ground, self.h.ink, 4.5) } }

    /// The theme's colour for code, so that it reads on `ground`: a comment may stand back.
    pub fn span(&self, capture: Capture, ground: u32) -> u32 {
        *self.spans.borrow_mut().entry((capture, ground)).or_insert_with(|| {
            legible(self.p.syntax_color(capture), ground, far(ground), if matches!(capture, Capture::Comment | Capture::DocComment) { 3.2 } else { 4.5 })
        })
    }
}

pub fn hues(p: &Palette) -> Hues {
    let [_, red, green, yellow, blue, magenta, cyan, ..] = p.terminal;
    let dark = contrast(p.bg, 0xffffff) > contrast(p.bg, 0);
    let ground = if dark { mix(mix(p.bg, p.sel_bg, 0.34), 0, 0.34) } else { mix(p.bg, p.sel_bg, 0.26) };
    let raised = if dark { mix(ground, p.fg, 0.1) } else { p.bg };
    // Where text stands it reads worst on this one of the two grounds.
    let worst = if dark { raised } else { ground };
    let ink = if dark { mix(p.fg, 0xffffff, 0.62) } else { mix(p.fg, ground, 0.08) };
    let ink = legible(ink, worst, if dark { 0xffffff } else { 0 }, 6.);

    let rule = Rule { ground, dark };
    // No line has the colour of an error.
    let mut kept = vec![rule.readable(strong(red, 0.45))];
    // The angle a colour takes when the theme's has none of its own.
    let line = [(blue, 4.45), (yellow, 1.5), (magenta, 5.6), (cyan, 3.4), (green, 2.45)].map(|(color, usual)| {
        let found = rule.apart(strong(color, usual), &kept);
        kept.push(found);
        found
    });
    let [blue, yellow, ..] = line;
    Hues {
        ground, ink, raised, edge: mix(ground, p.fg, if dark { 0.3 } else { 0.22 }), soft: legible(mix(ink, ground, 0.4), worst, ink, 4.8),
        line, yellow: legible(yellow, worst, ink, 4.5), lit: mix(p.bg, blue, if dark { 0.24 } else { 0.16 }),
    }
}

/// The ground of the line a step is at, on `on`.
pub fn lit(p: &Palette, on: u32) -> u32 { if contrast(p.selected_bg, on) >= 1.1 { p.selected_bg } else { mix(on, p.terminal[4], 0.25) } }

/// Text that stands back, on `fill`.
pub(crate) fn quiet(p: &Palette, fill: u32) -> u32 { legible(p.dim, fill, p.fg, 4.5) }

/// The pointer in the gutter, on `on`.
pub(crate) fn pointer(p: &Palette, on: u32) -> u32 { legible(p.terminal[3], on, far(on), 3.) }

/// The fill and the text of a value at the end of a line whose ground is `on`.
pub(crate) fn value(p: &Palette, on: u32, changed: bool) -> (u32, u32) {
    let hue = p.terminal[if changed { 3 } else { 4 }];
    let fill = mix(on, hue, 0.2);
    (fill, legible(hue, fill, far(fill), 4.5))
}

/// Black or white, whichever is further from `ground`.
pub fn far(ground: u32) -> u32 { if contrast(ground, 0xffffff) > contrast(ground, 0) { 0xffffff } else { 0 } }

/// The colours of what a Walkthrough shows on the editor's own ground, which is not a canvas's.
pub struct Look {
    pub ground: u32,
    pub ink: u32,
    pub soft: u32,
    pub note: u32,
    pub accent: u32,
    /// Text on a ground of the accent's colour.
    pub on_accent: u32,
    pub yellow: u32,
    pub card: u32,
    pub card_ink: u32,
    pub card_yellow: u32,
    blue: u32,
}

impl Look {
    pub fn new(inks: &Inks) -> Look {
        let (h, ground) = (inks.h, inks.p.bg);
        let accent = Look::on(h.line[0], ground);
        Look {
            ground, ink: Look::on(h.ink, ground), soft: Look::on(h.soft, ground), note: Look::on(mix(h.ink, ground, 0.18), ground), accent, on_accent: Look::on(if far(accent) == 0 { 0x14181f } else { 0xffffff }, accent),
            yellow: Look::on(h.yellow, ground), card: h.raised, card_ink: Look::on(h.ink, h.raised), card_yellow: Look::on(h.yellow, h.raised), blue: h.line[0],
        }
    }

    /// `color` as text on another ground, such as that of the line numbers.
    pub fn on(color: u32, ground: u32) -> u32 { legible(color, ground, far(ground), 4.5) }

    /// The explorer's count on a row's own ground.
    pub fn count(&self, ground: u32) -> u32 { Look::on(self.blue, ground) }
}

/// `color` moved toward `toward` only as far as it takes to read on `on` at `least` to one.
pub fn legible(color: u32, on: u32, toward: u32, least: f32) -> u32 {
    (0..=25).map(|k| mix(color, toward, k as f32 * 0.04)).find(|c| contrast(*c, on) >= least).unwrap_or(toward)
}

/// Lightness, chroma and angle in OKLab.
type Polar = [f64; 3];

struct Rule { ground: u32, dark: bool }

impl Rule {
    /// Lighter on a dark ground, darker on a light one, until it can be seen there as a line.
    fn readable(&self, [mut l, c, h]: Polar) -> u32 {
        let mut color = screen([l, c, h]);
        for _ in 0..60 {
            if contrast(color, self.ground) >= 3.2 { break; }
            l += if self.dark { 0.01 } else { -0.01 };
            color = screen([l, c, h]);
        }
        color
    }

    /// The theme's own colour when it is apart from those before it, else the nearest turn of it that is. Where turning
    /// alone does not do it, the colour gets stronger first and turns then.
    fn apart(&self, [l, c, h]: Polar, kept: &[u32]) -> u32 {
        for push in 0..6 {
            let push = f64::from(push);
            let [l, c] = [l + (if self.dark { 0.66 } else { 0.5 } - l) * push / 6., c + push * 0.02];
            let mut turn = 0.;
            while turn <= 0.6 + push * 0.5 {
                for side in [1., -1.] {
                    let color = self.readable([l, c, h + side * turn]);
                    if !alarms(color) && kept.iter().all(|k| distance(*k, color) >= APART) { return color; }
                }
                turn += 0.05;
            }
        }
        self.readable([l, c, h])
    }
}

/// What anyone reads as a red or a red orange, whatever the theme calls it: that is for what is wrong.
fn alarms(color: u32) -> bool { let [_, c, h] = polar(color); c > 0.1 && h > 0.1 && h < 0.95 }

/// A theme's colour with enough of it for a line; one without a hue of its own gets the `usual`.
fn strong(color: u32, usual: f64) -> Polar {
    let [l, c, h] = polar(color);
    [l, c.max(0.12), if c < 0.035 { usual } else { h }]
}

fn lab(color: u32) -> [f64; 3] {
    let [r, g, b] = [16, 8, 0].map(|shift| { let v = f64::from(color >> shift & 255) / 255.; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } });
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s]
}

fn polar(color: u32) -> Polar { let [l, a, b] = lab(color); [l, a.hypot(b), b.atan2(a)] }

/// How far apart two colours look.
fn distance(a: u32, b: u32) -> f64 {
    let ([l, a1, b1], [m, a2, b2]) = (lab(a), lab(b));
    100. * (l - m).hypot(a1 - a2).hypot(b1 - b2)
}

/// A colour of the screen: the chroma gives way where the screen has none so strong.
fn screen([lightness, mut chroma, angle]: Polar) -> u32 {
    loop {
        let (a, b) = (chroma * angle.cos(), chroma * angle.sin());
        let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (lightness - 0.0894841775 * a - 1.291485548 * b).powi(3);
        let rgb = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
        if chroma <= 0. || rgb.iter().all(|v| (-1e-4..1.0001).contains(v)) {
            return rgb.iter().fold(0, |color, v| {
                let v = v.clamp(0., 1.);
                let v = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
                color << 8 | (v * 255.).round() as u32
            });
        }
        chroma -= 0.004;
    }
}
