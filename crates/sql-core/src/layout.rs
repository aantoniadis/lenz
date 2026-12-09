//! How a window divides its room: the results pane's share of the height under Lenz Code's view, and the chart side
//! bar's width beside the chart. Both adapters draw from these and clamp through them, so a drag, a menu step and a
//! resize keep the same minimums in the window and the terminal. They last for the window's session.

/// The share of the room the pane takes by default, in thousandths.
pub const DEFAULT_SHARE: u16 = 400;
/// A menu step's change of the share, and the shares it stops at.
pub const STEP: u16 = 100;
const MIN_STEP: u16 = 100;
const MAX_STEP: u16 = 900;
/// The pane keeps its heading, a row and its summary.
pub const MIN_PANE: f32 = 3.0;
/// The chart side bar's width in character cells by default, and the narrowest it gets (where its four kinds fit).
pub const DEFAULT_BAR: u16 = 24;
pub const MIN_BAR: u16 = 20;
/// The chart keeps this many cells beside its bar; a narrower pane puts the bar above the chart.
pub const MIN_CHART: u16 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The pane's share, set by a drag or a step; `None`: [`DEFAULT_SHARE`].
    pub share: Option<u16>,
    /// The chart side bar's width in cells.
    pub bar: u16,
    /// Whether the chart side bar shows.
    pub bar_shown: bool,
    /// While the pane is maximized: its share before, to return to.
    restore: Option<Option<u16>>,
}

impl Default for Layout {
    fn default() -> Self { Self { share: None, bar: DEFAULT_BAR, bar_shown: true, restore: None } }
}

impl Layout {
    pub fn share(&self) -> u16 { self.share.unwrap_or(DEFAULT_SHARE) }

    /// The lines of a `room`-line area the pane takes: its share, leaving Lenz Code's view `editor` lines while the
    /// pane keeps [`MIN_PANE`]; in a smaller room, the pane's minimum first.
    pub fn pane_lines(&self, room: f32, editor: f32) -> f32 {
        let room = room.max(0.0);
        (room * f32::from(self.share()) / 1000.0).min(room - editor).max(MIN_PANE.min(room))
    }

    /// The share that gives the pane `lines` of a `room`-line area (a drag's end).
    pub fn share_of(lines: f32, room: f32) -> u16 {
        if room <= 0.0 { return DEFAULT_SHARE; }
        (lines / room * 1000.0).round().clamp(0.0, 1000.0) as u16
    }

    /// A share set by a drag or a step; it ends a maximized pane.
    pub(crate) fn set_share(&mut self, share: u16) {
        self.share = Some(share.min(1000));
        self.restore = None;
    }

    /// The pane at its default height again; it ends a maximized pane.
    pub(crate) fn reset(&mut self) { (self.share, self.restore) = (None, None); }

    /// Whether the pane is maximized: Maximize Results returns it to its share before.
    pub fn maximized(&self) -> bool { self.restore.is_some() }

    /// Gives the pane all the room Lenz Code's view leaves it, or returns it to its share before.
    pub(crate) fn toggle_maximized(&mut self) {
        match self.restore.take() {
            Some(before) => self.share = before,
            None => (self.restore, self.share) = (Some(self.share), Some(1000)),
        }
    }

    /// The next menu step's share, taller or shorter, or why there is none.
    pub(crate) fn step(&self, taller: bool) -> Result<u16, &'static str> {
        let share = self.share();
        match taller {
            true if share >= MAX_STEP => Err("The results pane is at its tallest step"),
            false if share <= MIN_STEP => Err("The results pane is at its shortest step"),
            true => Ok((share / STEP + 1).min(MAX_STEP / STEP) * STEP),
            false => Ok((share.div_ceil(STEP) - 1).max(MIN_STEP / STEP) * STEP),
        }
    }

    /// The side bar's width in a `pane`-cell wide pane: its own, leaving the chart [`MIN_CHART`]; `None` when it is
    /// hidden or the pane is too narrow to keep it beside the chart.
    pub fn bar_cells(&self, pane: f32) -> Option<f32> {
        let room = pane - f32::from(MIN_CHART);
        (self.bar_shown && room >= f32::from(MIN_BAR)).then(|| f32::from(self.bar).min(room))
    }

    pub(crate) fn set_bar(&mut self, cells: u16) { self.bar = cells.clamp(MIN_BAR, u16::MAX / 2); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pane_keeps_its_share_within_both_minimums_also_in_a_tiny_room() {
        let mut l = Layout::default();
        assert_eq!(l.pane_lines(50.0, 6.0), 20.0);
        l.set_share(980);
        assert_eq!(l.pane_lines(50.0, 6.0), 44.0, "Lenz Code's view keeps its lines");
        l.set_share(10);
        assert_eq!(l.pane_lines(50.0, 6.0), MIN_PANE);
        assert_eq!(l.pane_lines(5.0, 6.0), MIN_PANE, "in a tiny room the pane's minimum wins");
        assert_eq!(l.pane_lines(2.0, 6.0), 2.0);
        assert_eq!(l.pane_lines(-4.0, 6.0), 0.0);
        assert_eq!(Layout::share_of(20.0, 50.0), 400);
        assert_eq!(Layout::share_of(99.0, 50.0), 1000);
        assert_eq!(Layout::share_of(3.0, 0.0), DEFAULT_SHARE);
    }

    #[test]
    fn steps_round_to_tenths_and_stop_at_the_ends() {
        let mut l = Layout::default();
        assert_eq!(l.step(true), Ok(500));
        assert_eq!(l.step(false), Ok(300));
        l.set_share(437);
        assert_eq!((l.step(true), l.step(false)), (Ok(500), Ok(400)));
        l.set_share(900);
        assert!(l.step(true).is_err());
        l.set_share(100);
        assert!(l.step(false).is_err());
        l.set_share(40);
        assert!(l.step(false).is_err());
        assert_eq!(l.step(true), Ok(100));
    }

    #[test]
    fn maximize_takes_the_room_and_returns_to_the_share_before_and_a_drag_ends_it() {
        let mut l = Layout::default();
        l.set_share(300);
        l.toggle_maximized();
        assert!(l.maximized());
        assert_eq!(l.pane_lines(50.0, 6.0), 44.0, "all the room Lenz Code's view leaves");
        l.toggle_maximized();
        assert_eq!((l.maximized(), l.share()), (false, 300));
        l.toggle_maximized();
        l.set_share(500);
        assert!(!l.maximized(), "a drag ends it");
        l.toggle_maximized();
        l.reset();
        assert_eq!((l.maximized(), l.share()), (false, DEFAULT_SHARE));
    }

    #[test]
    fn the_bar_leaves_the_chart_its_room_or_goes_above_it() {
        let mut l = Layout::default();
        assert_eq!(l.bar_cells(100.0), Some(24.0));
        assert_eq!(l.bar_cells(60.0), Some(24.0));
        assert_eq!(l.bar_cells(58.0), Some(22.0), "the chart keeps its cells");
        assert_eq!(l.bar_cells(55.0), None, "the bar keeps its minimum: above the chart");
        assert_eq!(l.bar_cells(51.0), None, "too narrow: above the chart");
        l.set_bar(70);
        assert_eq!(l.bar_cells(100.0), Some(64.0));
        l.set_bar(2);
        assert_eq!(l.bar, MIN_BAR);
        l.bar_shown = false;
        assert_eq!(l.bar_cells(100.0), None);
    }
}
