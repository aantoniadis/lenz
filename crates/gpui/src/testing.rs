//! Windows for the adapters' tests: opening one is asynchronous, a test wants it now.

use gpui::{App, Entity, Render, Task, TestAppContext, WindowHandle};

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
