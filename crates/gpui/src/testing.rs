//! Windows for the adapters' tests: opening one is asynchronous, a test wants it now.

use gpui::{App, Entity, Keystroke, Render, Task, TestAppContext, VisualTestContext, WindowHandle};

/// What `open` opens, once its window is there.
pub fn opened<T: 'static>(cx: &TestAppContext, open: impl FnOnce(&mut App) -> Task<gpui::Result<T>>) -> T {
    let opening = cx.update(open);
    cx.foreground_executor().block_test(opening).expect("open window")
}

/// A window of the default size showing `view`.
pub fn window<V: Render>(cx: &TestAppContext, view: &Entity<V>) -> WindowHandle<V> {
    let view = view.clone();
    opened(cx, |cx| cx.open_window(Default::default(), |_, _| view))
}

/// A key held down between two frames.
pub trait PressTimes {
    /// Presses `key` `times` times. Each press goes through the window as `simulate_keystrokes` sends it, but the window
    /// is drawn once, at the end, not after each: a walk down a menu of hundreds of rows costs one frame.
    fn press_times(&mut self, key: &'static str, times: usize);
}

impl PressTimes for VisualTestContext {
    fn press_times(&mut self, key: &'static str, times: usize) {
        let key = Keystroke::parse(key).expect("a key");
        self.update(|window, cx| for _ in 0..times { window.dispatch_keystroke(key.clone(), cx); });
        self.run_until_parked();
    }
}
