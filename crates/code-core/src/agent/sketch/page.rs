//! What both apps keep of a Sketch on screen: its page as it was laid out, until what shows changes, and how far its three
//! parts are scrolled. In the units of the one who draws it, from the top left of the body under its title.
use std::rc::Rc;

use crate::agent::canvas::chart::Area;
use crate::agent::canvas::chart::code::{Board, Part};
use crate::agent::lineage::panel::Waiting;
use crate::session::SketchCommand;

use super::SketchView;

/// What an app keeps of a Sketch between frames, by its tab.
#[derive(Default)]
pub struct Page {
    scroll: [f32; 3],
    seen: Option<Seen>,
    kept: Option<(Kept, Rc<Board>)>,
}

/// What a page was laid out for: the view as it was then, its size and that of the letters, and how long the Agent had worked.
#[derive(PartialEq)]
struct Kept { id: u64, generation: u64, size: [f32; 4], waiting: Option<Waiting> }

/// Where the user was: the parts follow when that is another place.
#[derive(Clone, PartialEq)]
struct Seen { runs: Vec<u64>, selected: Option<(usize, usize)>, chip: Option<usize>, size: [f32; 4] }

impl Page {
    /// The page of `view`, from `lay` where the one there was is of something else. It follows the user to another line or Case.
    pub fn board(&mut self, view: &SketchView, size: [f32; 4], lay: impl FnOnce() -> Board) -> Rc<Board> {
        let now = Kept { id: view.id, generation: view.generation(), size, waiting: view.waiting() };
        let board = match self.kept.take() {
            Some((kept, board)) if kept == now => board,
            _ => Rc::new(lay()),
        };
        self.kept = Some((now, board.clone()));
        let seen = Seen { runs: view.runs.iter().map(|r| r.request).collect(), selected: view.selected, chip: view.chip, size };
        let before = self.seen.replace(seen.clone());
        for ((part, pane), scroll) in board.panes().into_iter().zip(&mut self.scroll) {
            let moved = before.as_ref().is_none_or(|b| b.runs != seen.runs || b.size != seen.size || if part == Part::Cases { b.chip != seen.chip } else { b.selected != seen.selected });
            let high = pane.area.h;
            if let Some([top, end]) = pane.at.filter(|_| moved) {
                let out = top < *scroll || end > *scroll + high;
                // The code goes with what comes before and after it; the list moves as little as it takes.
                if out && part == Part::Code { *scroll = if end - top > high * 0.6 { top } else { top - (high - (end - top)) / 3. }.floor(); }
                else if out { *scroll = scroll.max(end - high).min(top); }
            }
            *scroll = scroll.clamp(0., (pane.high - high).max(0.));
        }
        board
    }

    /// How far each part is scrolled, in the order of [`Board::panes`].
    pub fn scrolls(&self) -> [f32; 3] { self.scroll }

    /// Scrolls a part by so much, within what it holds. Whether that moved it.
    pub fn scroll(&mut self, part: Part, by: f32) -> bool {
        let Some((_, board)) = &self.kept else { return false };
        board.panes().into_iter().zip(&mut self.scroll).filter(|((p, _), _)| *p == part).any(|((_, pane), scroll)| {
            let to = (*scroll + by).clamp(0., (pane.high - pane.area.h).max(0.));
            std::mem::replace(scroll, to) != to
        })
    }

    /// Keeps only how far it is scrolled, while it does not show.
    pub fn rest(&mut self) { self.kept = None; }
}

impl Board {
    /// How many lines that run a page of them holds, about.
    pub fn page(&self) -> usize { ((self.runs.layer.marks.len() as f32 * self.runs.area.h / self.runs.high.max(1.)) as usize).max(1) }

    /// The part at a point, for the wheel: over anything else the one nearest to it along the page.
    pub fn part(&self, x: f32, y: f32) -> Part {
        let over = |a: &Area| x >= a.x && x < a.x + a.w;
        if y < self.cases.area.y + self.cases.area.h { return Part::Cases; }
        if over(&self.code.area) && (!over(&self.runs.area) || y >= self.code.area.y) { Part::Code } else { Part::Runs }
    }

    /// What a press at a point does, and where that is on the page, with the parts scrolled so far.
    pub fn hit(&self, x: f32, y: f32, scrolls: [f32; 3]) -> Option<(Area, &SketchCommand)> {
        let over = |a: &Area, y: f32| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        for ((_, pane), scroll) in self.panes().into_iter().zip(scrolls) {
            if !over(&pane.area, y) { continue; }
            let down = pane.area.y - scroll;
            if let Some((a, command)) = pane.layer.hits.iter().find(|(a, _)| over(a, y - down)) { return Some((Area { y: a.y + down, ..*a }, command)); }
        }
        self.still.hits.iter().find(|(a, _)| over(a, y)).map(|(a, command)| (*a, command))
    }
}
