//! Hierarchy markers in the terminal gutter: kept on pinned (sticky) lines, and dropped before the text would be
//! narrower than 8 columns.
use super::*;

fn draw(a: &mut App, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    terminal.backend().buffer().clone()
}

#[test]
fn hierarchy_markers_stay_on_sticky_lines_and_go_before_the_text_is_too_narrow() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("animal.rb"), "class Animal\n  def speak\n  end\nend\n").unwrap();
    let notes: String = (0..60).map(|i| format!("  # note {i}\n")).collect();
    std::fs::write(dir.path().join("dog.rb"), format!("class Dog < Animal\n{notes}  def speak\n    super\n  end\nend\n")).unwrap();
    let mut a = app(dir.path());
    a.dispatch(Command::OpenRetained(dir.path().join("dog.rb")));
    a.focus = crate::app::Focus::Text;
    // The markers come from the symbol index and the sticky lines from the parse's declarations: two results that
    // arrive in either order, so wait for both.
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| a.session.state().has_hierarchy_marks(t.id())
        && a.session.state().view(t.id()).is_some_and(|v| v.declarations().is_some())));
    // Scrolled into the class: its first line is pinned over the text, with its ↑.
    a.dispatch(Command::Scroll(30));
    let buf = draw(&mut a, 100, 24);
    let g = &a.layout.panes[0];
    let x = g.mark_x.expect("a file with markers has their cells");
    let pinned = g.marks.iter().find(|(_, m)| m.line == 0).expect("the sticky class line keeps its marker").0;
    assert_eq!((buf[(x, pinned)].symbol(), buf[(x + 1, pinned)].symbol()), ("↑", " "));
    assert_eq!(g.marks.iter().filter(|(y, _)| *y == pinned).count(), 1, "the scrolled line under it does not keep its own");
    // Narrowed: the cells go before the text would be under 8 columns, and come back with the room.
    let mut dropped = false;
    for width in (12..60).rev() {
        draw(&mut a, width, 24);
        let g = &a.layout.panes[0];
        if g.mark_x.is_some() { assert!(g.text.width >= 8, "width {width}: text {}", g.text.width); } else { dropped = true; }
    }
    assert!(dropped, "a narrow pane has no marker cells");
    draw(&mut a, 100, 24);
    assert!(a.layout.panes[0].mark_x.is_some());
}
