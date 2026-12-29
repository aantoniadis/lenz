//! The colours of a chart's series, bars and slices: a palette for all of them, and a colour of its own for one. Each
//! palette has a set for light and for dark backgrounds, in an order that keeps neighbours apart.
use std::{cell::Cell, sync::Arc};

use code_core::session::Session;
use lenz_content::theme::{Palette, mix};
use serde::Deserialize;

use crate::{Command, Dialog, Editor, Pick, PickKind, PickRow, Results, Sql, chart::{COLORS, Chart, Kind, Plot, Shape}, dash::{Dash, file::Change}};

/// The colours series take by turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colors {
    /// The theme's own.
    #[default]
    Theme,
    Vivid,
    /// Any two differ to readers with a colour deficiency, also those not side by side.
    #[serde(rename = "color-blind-safe")]
    Safe,
    Warm,
    Cool,
    Muted,
}

type Set = [u32; COLORS];

// Chosen by search over hue, chroma and lightness, for the least difference between neighbours, and between any two,
// as seen with normal vision, protanopia, deuteranopia and tritanopia; the tests hold them to it.
const VIVID: [Set; 2] = [[0x2968d4, 0xd14502, 0x04c6b8, 0xbc267c, 0xd5aa02, 0x8754b0, 0x7ac16a], [0x4183f2, 0xea5b24, 0x2bdbcd, 0xce438d, 0xeabb0e, 0x9965c3, 0x8edb7d]];
const SAFE: [Set; 2] = [[0x3faef6, 0x7f5403, 0x8e5ce6, 0xbab30b, 0x003d31, 0xda6d78, 0x65207f], [0x1e6c9d, 0xe89d00, 0x9f74f1, 0xf6ef44, 0x56ab95, 0xaa3246, 0xd7bae5]];
const WARM: [Set; 2] = [[0xa24411, 0xc8a527, 0x733a5f, 0xbd896a, 0x861314, 0x7e822a, 0xf38cad], [0xfd8248, 0x786100, 0xc871a9, 0xfbccb1, 0xcd5950, 0xc4ca73, 0x9d4363]];
const COOL: [Set; 2] = [[0x0e2ba3, 0x099066, 0x51236d, 0x3298cf, 0x154a00, 0x6a4dc6, 0x37bfac], [0x3a67e7, 0x4fdda7, 0x8744b1, 0x95c4e2, 0x397b26, 0x977ffc, 0xbbf2e7]];
const MUTED: [Set; 2] = [[0x77a9d2, 0x6c4a28, 0x5b9f8c, 0x855069, 0xb4a36a, 0x4c4671, 0xaf6651], [0xb8ddfb, 0x98683a, 0x8dcebb, 0xa1798b, 0xe6d7a4, 0x706a9d, 0xd88f7a]];

/// Whether `palette` is dark, as an index of a pair of sets.
fn dark(palette: &Palette) -> usize {
    let light = |c: u32| 299 * (c >> 16 & 255) + 587 * (c >> 8 & 255) + 114 * (c & 255);
    usize::from(light(palette.bg) < light(palette.fg))
}

impl Colors {
    pub const ALL: [Colors; 6] = [Colors::Theme, Colors::Vivid, Colors::Safe, Colors::Warm, Colors::Cool, Colors::Muted];

    pub fn label(self) -> &'static str {
        match self {
            Colors::Theme => "Theme",
            Colors::Vivid => "Vivid",
            Colors::Safe => "Color-Blind Safe",
            Colors::Warm => "Warm",
            Colors::Cool => "Cool",
            Colors::Muted => "Muted",
        }
    }

    /// Its name in a file.
    pub fn word(self) -> String { self.label().to_lowercase().replace(' ', "-") }

    fn about(self) -> &'static str {
        match self {
            Colors::Theme => "The colors of the editor's theme",
            Colors::Vivid => "Clear, saturated colors",
            Colors::Safe => "Told apart with any color deficiency",
            Colors::Warm => "Reds, golds and browns",
            Colors::Cool => "Blues, greens and violets",
            Colors::Muted => "Quiet colors",
        }
    }

    /// Its colours over `palette`'s background.
    pub fn list(self, palette: &Palette) -> Set {
        match self {
            Colors::Theme => of_theme(palette),
            Colors::Vivid => VIVID[dark(palette)],
            Colors::Safe => SAFE[dark(palette)],
            Colors::Warm => WARM[dark(palette)],
            Colors::Cool => COOL[dark(palette)],
            Colors::Muted => MUTED[dark(palette)],
        }
    }
}

/// The accent, then the terminal palette's yellow, blue, green, magenta, red and cyan, without those that look like one
/// before: many themes' accent is their blue. What they leave is filled with mixes of two of them.
fn of_theme(palette: &Palette) -> Set {
    // The charts of a page ask many times for the same theme's.
    thread_local!(static LAST: Cell<Option<(Set, Set)>> = const { Cell::new(None) });
    let t = &palette.terminal;
    let from = [palette.accent, t[3], t[4], t[2], t[5], t[1], t[6]];
    if let Some((of, list)) = LAST.get() && of == from { return list; }
    let more = [mix(t[1], t[3], 0.5), mix(t[5], t[4], 0.4), mix(t[2], palette.bg, 0.45), mix(t[3], palette.bg, 0.45), mix(t[5], palette.bg, 0.45), mix(palette.fg, palette.bg, 0.4)];
    let mut list: Vec<u32> = Vec::with_capacity(COLORS);
    // Fewer are left the more they must differ.
    for least in [ALIKE, ALIKE / 2.0, 0.0] {
        for c in from.into_iter().chain(more) {
            if list.len() < COLORS && !list.contains(&c) && list.iter().all(|l| apart(*l, c) >= least) { list.push(c); }
        }
    }
    let mut set = from;
    for (place, c) in set.iter_mut().zip(list) { *place = c; }
    LAST.set(Some((from, set)));
    set
}

/// Two colours less apart than this look the same in a chart.
const ALIKE: f64 = 9.0;

fn linear(c: u32) -> [f64; 3] { [16, 8, 0].map(|s| f64::from(c >> s & 255) / 255.0).map(|v| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }) }

/// Oklab: a space where distance is about how different two colours look.
fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s, 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s, 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s]
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 { 100.0 * a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt() }

fn apart(a: u32, b: u32) -> f64 { far(oklab(linear(a)), oklab(linear(b))) }

/// The colour one series, bar or slice has whatever the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Hue { Blue, Orange, Teal, Yellow, Pink, Green, Purple, Red, Gray, /** As `#rrggbb`. */ Own(u32) }

impl TryFrom<String> for Hue {
    type Error = String;
    fn try_from(text: String) -> Result<Self, String> { Hue::parse(&text).ok_or_else(|| format!("“{text}” is no color: name one, such as blue, or write it as #1a73e8")) }
}

impl Hue {
    pub const ALL: [Hue; 9] = [Hue::Blue, Hue::Orange, Hue::Teal, Hue::Yellow, Hue::Pink, Hue::Green, Hue::Purple, Hue::Red, Hue::Gray];

    pub fn label(self) -> String {
        match self {
            Hue::Blue => "Blue",
            Hue::Orange => "Orange",
            Hue::Teal => "Teal",
            Hue::Yellow => "Yellow",
            Hue::Pink => "Pink",
            Hue::Green => "Green",
            Hue::Purple => "Purple",
            Hue::Red => "Red",
            Hue::Gray => "Gray",
            Hue::Own(c) => return format!("#{c:06x}"),
        }.to_owned()
    }

    pub fn word(self) -> String { self.label().to_lowercase() }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') { return (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(hex, 16).ok().map(Hue::Own))?; }
        Hue::ALL.into_iter().find(|h| h.label().eq_ignore_ascii_case(text))
    }

    pub fn on(self, palette: &Palette) -> u32 {
        let pair = match self {
            Hue::Blue => [0x257de0, 0x338ced],
            Hue::Orange => [0xf47230, 0xe76624],
            Hue::Teal => [0x00b894, 0x00a888],
            Hue::Yellow => [0xe09a00, 0xe5b52a],
            Hue::Pink => [0xe56a9c, 0xe24d8b],
            Hue::Green => [0x008a17, 0x0aac23],
            Hue::Purple => [0x6a4ce2, 0x9887ef],
            Hue::Red => [0xd83a3b, 0xeb6263],
            Hue::Gray => [0x9a9a9a, 0x8c8c8c],
            Hue::Own(c) => [c, c],
        };
        pair[dark(palette)]
    }
}

/// The colours of the parts named, over those of the palette.
pub type Named = Vec<(String, Hue)>;

/// `named` with `part`'s colour changed, or left to the palette.
pub(crate) fn set(named: &mut Named, part: &str, hue: Option<Hue>) {
    let known = named.iter().position(|(n, _)| n == part);
    match (known, hue) {
        (Some(i), Some(hue)) => named[i].1 = hue,
        (Some(i), None) => { named.remove(i); }
        (None, Some(hue)) => named.push((part.to_owned(), hue)),
        (None, None) => {}
    }
}

/// The colours a row of a list shows beside its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inks {
    #[default]
    None,
    All(Colors),
    /// One of a palette's, by its place.
    Of(Colors, usize),
    One(Hue),
}

impl Inks {
    pub fn list(self, palette: &Palette) -> Vec<u32> {
        match self {
            Inks::None => Vec::new(),
            Inks::All(colors) => colors.list(palette).to_vec(),
            Inks::Of(colors, i) => vec![colors.list(palette)[i % COLORS]],
            Inks::One(hue) => vec![hue.on(palette)],
        }
    }
}

/// What the colours chosen from a list are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Painted {
    /// The shown result's chart.
    Shown,
    /// Every chart of the dashboard in front.
    Page,
    /// Its selected chart, there alone.
    Tile,
}

/// A row of the list of colours.
enum Row { Colors(Option<Colors>), Part(usize) }

const HEX: &str = "Type it above, as #1a73e8";

impl Sql {
    /// What `of` has now: its plots, and its palette.
    fn painted(&self, of: Painted, editor: &Session) -> Option<(Vec<Arc<Plot>>, Option<Colors>)> {
        if of == Painted::Shown {
            let s = self.results(editor).and_then(Results::shown)?;
            return Some((vec![s.plot.clone()?], Some(s.chart.as_ref()?.colors)));
        }
        let b = self.board(editor)?;
        if of == Painted::Tile { return Some((b.plot(b.selected).cloned().into_iter().collect(), b.sheet.tiles.get(b.selected)?.colors)); }
        Some(((0..b.cells.len()).filter_map(|i| b.plot(i).cloned()).collect(), Some(b.sheet.colors)))
    }

    /// Opens the list of palettes and of `of`'s parts, at the palette it has.
    pub(crate) fn choose_colors(&mut self, of: Painted, editor: &Session) {
        let Some((plots, now)) = self.painted(of, editor) else { return };
        let mut parts: Vec<String> = Vec::new();
        for name in plots.iter().flat_map(|p| p.parts()) { if !name.is_empty() && !parts.contains(&name) { parts.push(name); } }
        self.parts = parts;
        let selected = self.color_rows(of, "").iter().position(|r| matches!(r, Row::Colors(c) if *c == now)).unwrap_or(0);
        self.dialog = Some(Dialog::Pick(Pick { kind: PickKind::Colors(of), selected, filter: String::new() }));
    }

    /// Opens the list of colours for part `part` of the shown chart.
    pub(crate) fn choose_ink(&mut self, part: usize, editor: &Session) {
        let Some((plots, _)) = self.painted(Painted::Shown, editor) else { return };
        self.parts = plots.iter().flat_map(|p| p.parts()).collect();
        self.open_inks(Painted::Shown, part, false, editor);
    }

    fn open_inks(&mut self, of: Painted, part: usize, back: bool, editor: &Session) {
        let selected = match self.part_inks(of, part, editor) { Inks::One(hue) => Hue::ALL.iter().position(|h| *h == hue).map_or(0, |i| i + 1), _ => 0 };
        self.dialog = Some(Dialog::Pick(Pick { kind: PickKind::Ink { of, part, back }, selected, filter: String::new() }));
    }

    fn part_inks(&self, of: Painted, part: usize, editor: &Session) -> Inks {
        let (Some(name), Some((plots, _))) = (self.parts.get(part), self.painted(of, editor)) else { return Inks::None };
        plots.iter().find_map(|p| p.parts().iter().position(|n| n == name).map(|i| p.inks(i))).unwrap_or_default()
    }

    fn color_rows(&self, of: Painted, filter: &str) -> Vec<Row> {
        let words = filter.trim().to_lowercase();
        let holds = |name: &str| name.to_lowercase().contains(&words);
        let own = (of == Painted::Tile && holds(PAGES)).then_some(Row::Colors(None));
        own.into_iter().chain(Colors::ALL.into_iter().filter(|c| holds(c.label())).map(|c| Row::Colors(Some(c))))
            .chain(self.parts.iter().enumerate().filter(|(_, n)| holds(n)).map(|(i, _)| Row::Part(i))).collect()
    }

    /// The hues `filter` leaves: `None` is the palette's.
    fn hue_rows(filter: &str) -> Vec<Option<Hue>> {
        if filter.trim().starts_with('#') { return Hue::parse(filter).map(Some).into_iter().collect(); }
        let words = filter.trim().to_lowercase();
        std::iter::once(None).filter(|_| PALETTES.to_lowercase().contains(&words)).chain(Hue::ALL.into_iter().filter(|h| h.word().contains(&words)).map(Some)).collect()
    }

    /// The title and rows of a list of colours.
    pub(crate) fn pick_colors(&self, p: &Pick, editor: &Session) -> Option<(String, Vec<PickRow>)> {
        let row = |label: String, detail: String, inks| PickRow { label, detail, ready: Ok(()), inks };
        Some(match p.kind {
            PickKind::Colors(of) => {
                let title = match of { Painted::Shown | Painted::Tile => Command::ChooseColors.label(), Painted::Page => Dash::Colors.label() }.trim_end_matches('…');
                let page = self.board(editor).map_or(Colors::Theme, |b| b.sheet.colors);
                let mut rows: Vec<PickRow> = self.color_rows(of, &p.filter).into_iter().map(|r| match r {
                    Row::Colors(Some(c)) => row(c.label().into(), c.about().into(), Inks::All(c)),
                    Row::Colors(None) => row(PAGES.into(), page.label().into(), Inks::All(page)),
                    Row::Part(i) => {
                        let inks = self.part_inks(of, i, editor);
                        row(self.parts[i].clone(), match inks { Inks::One(hue) => hue.label(), _ => String::new() }, inks)
                    }
                }).collect();
                if rows.is_empty() { rows.push(PickRow { label: "No colors found".into(), ready: Err("Change the text above"), ..PickRow::default() }); }
                (title.to_owned(), rows)
            }
            PickKind::Ink { part, .. } => {
                let mut rows: Vec<PickRow> = Self::hue_rows(&p.filter).into_iter().map(|h| h.map_or_else(|| row(PALETTES.into(), String::new(), Inks::None), |h| row(h.label(), String::new(), Inks::One(h)))).collect();
                if rows.is_empty() || p.filter.trim().is_empty() { rows.push(PickRow { label: "Another Color".into(), ready: Err(HEX), ..PickRow::default() }); }
                (format!("Color of {}", self.parts.get(part)?), rows)
            }
            _ => return None,
        })
    }

    pub(crate) fn choose_color(&mut self, p: &Pick, editor: &mut dyn Editor) {
        match p.kind {
            PickKind::Colors(of) => match self.color_rows(of, &p.filter).get(p.selected) {
                Some(Row::Colors(colors)) => {
                    self.dialog = None;
                    match (of, *colors) {
                        (Painted::Shown, Some(colors)) => { self.apply(Command::ChartColors(colors), editor); }
                        (Painted::Shown, None) => {}
                        (Painted::Page | Painted::Tile, colors) => self.dash_paint(of, |tile| Change::Colors(tile, colors), editor),
                    }
                }
                Some(Row::Part(i)) => self.open_inks(of, *i, true, editor.session()),
                None => {}
            },
            PickKind::Ink { of, part, back } => {
                let (Some(hue), Some(name)) = (Self::hue_rows(&p.filter).get(p.selected).copied(), self.parts.get(part).cloned()) else { return };
                self.dialog = None;
                if of == Painted::Shown { self.apply(Command::ChartInk { part: name, hue }, editor); }
                else { self.dash_paint(of, |tile| Change::Ink(tile, name, hue), editor); }
                // Another part's may be next.
                if back { self.dialog = Some(Dialog::Pick(Pick { kind: PickKind::Colors(of), selected: Colors::ALL.len() + usize::from(of == Painted::Tile) + part, filter: String::new() })); }
            }
            _ => {}
        }
    }

    fn dash_paint(&mut self, of: Painted, change: impl FnOnce(Option<usize>) -> Change, editor: &mut dyn Editor) {
        let Some(tile) = self.board(editor.session()).map(|b| b.selected) else { return };
        self.dash_change(&[change((of == Painted::Tile).then_some(tile))], editor);
    }
}

const PAGES: &str = "Dashboard's Colors";
const PALETTES: &str = "Palette's Color";

impl Plot {
    /// Colours it by `colors`, and the parts `named` by their own, of which the last list's go first.
    pub(crate) fn paint(&mut self, colors: Colors, named: &[&Named]) {
        self.colors = colors;
        self.own = if named.iter().all(|n| n.is_empty()) { Vec::new() } else {
            self.parts().iter().map(|part| named.iter().rev().find_map(|n| n.iter().find(|(name, _)| name == part)).map(|(_, hue)| *hue)).collect()
        };
    }

    /// What part `i` is coloured by.
    pub fn inks(&self, i: usize) -> Inks {
        match (self.own.get(i), &self.shape) {
            (Some(Some(hue)), _) => Inks::One(*hue),
            // A heatmap's lines have places, not colours.
            (_, Shape::Grid(_) | Shape::Table(_)) => Inks::Of(self.colors, 0),
            _ => Inks::Of(self.colors, self.tint.get(i).copied().unwrap_or(i)),
        }
    }
}

impl Chart {
    /// Whether it has parts to colour.
    pub(crate) fn colored(&self) -> bool { self.kind != Kind::Number && (self.kind != Kind::Pivot || self.pivot.shaded) }
}

#[cfg(test)]
mod tests {
    use lenz_content::theme;

    use super::*;

    /// How a colour looks with protanopia, deuteranopia and tritanopia (Machado, Oliveira and Fernandes, 2009).
    const SEEN: [[[f64; 3]; 3]; 3] = [
        [[0.152_286, 1.052_583, -0.204_868], [0.114_503, 0.786_281, 0.099_216], [-0.003_882, -0.048_116, 1.051_998]],
        [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_82, 0.042_94, 0.968_881]],
        [[1.255_528, -0.076_749, -0.178_779], [-0.078_411, 0.930_809, 0.147_602], [0.004_733, 0.691_367, 0.303_9]],
    ];

    /// The least two colours differ, with normal vision and with the deficiency that sees them most alike.
    fn least(a: u32, b: u32) -> (f64, f64) {
        let seen = |c: u32, m: &[[f64; 3]; 3]| oklab(m.map(|row| row.iter().zip(linear(c)).map(|(m, v)| m * v).sum::<f64>().clamp(0.0, 1.0)));
        (apart(a, b), SEEN.iter().map(|m| far(seen(a, m), seen(b, m))).fold(f64::MAX, f64::min))
    }

    fn pairs(set: &Set, beside: bool) -> (f64, f64) {
        let mut out = (f64::MAX, f64::MAX);
        for i in 0..COLORS { for j in i + 1..COLORS {
            if beside && j != i + 1 && (i, j) != (0, COLORS - 1) { continue; }
            let (a, b) = least(set[i], set[j]);
            out = (out.0.min(a), out.1.min(b));
        } }
        out
    }

    fn themes() -> Vec<(String, Palette)> { theme::builtin_entries().into_iter().map(|e| (e.id, *e.palette)).collect() }

    #[test]
    fn every_palette_keeps_its_colours_apart_and_off_the_background_in_every_theme() {
        for (name, p) in themes() {
            for colors in Colors::ALL {
                let set = colors.list(&p);
                let ((all, blind), (beside, blind_beside)) = (pairs(&set, false), pairs(&set, true));
                let said = format!("{name} {}: {all:.1} {blind:.1} beside {beside:.1} {blind_beside:.1} {:x?}", colors.label(), set);
                assert!(all >= 4.4 && beside >= 8.0, "{said}");
                if colors != Colors::Theme { assert!(all >= 9.0 && beside >= 20.0 && blind_beside >= 12.0, "{said}"); }
                if colors == Colors::Safe { assert!(all >= 20.0 && blind >= 10.0, "{said}"); }
                for c in set { assert!(theme::contrast(c, p.bg) >= 1.7, "{said}: {c:06x} on {:06x} {:.2}", p.bg, theme::contrast(c, p.bg)); }
            }
            for hue in Hue::ALL { assert!(theme::contrast(hue.on(&p), p.bg) >= 1.7, "{name} {hue:?}"); }
        }
    }

    #[test]
    fn colours_are_read_as_they_are_written() {
        for h in Hue::ALL.into_iter().chain([Hue::Own(0x0a66c2), Hue::Own(0)]) { assert_eq!(Hue::parse(&h.word()), Some(h)); }
        for no in ["", "#", "#12345", "#1234567", "#+12345", "bluish", "#ééé"] { assert_eq!(Hue::parse(no), None, "{no}"); }
        #[derive(Deserialize)]
        struct Of { c: Colors }
        for c in Colors::ALL { assert_eq!(toml::from_str::<Of>(&format!("c = \"{}\"", c.word())).unwrap().c, c); }
    }
}
