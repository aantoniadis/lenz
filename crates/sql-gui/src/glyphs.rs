//! The codicons Lenz SQL draws in its toolbar, result tabs, dialogs and Database panel, all from the embedded Lenz
//! Icons ([`lenz_gpui::icon_font`]), so every icon draws whatever fonts are installed. Each must be in
//! `scripts/lenz-icons.py`'s list; `every_icon_the_window_draws_is_in_the_embedded_font` checks [`ALL`].

// Codicons by name (https://microsoft.github.io/vscode-codicons/dist/codicon.html).
pub(crate) const PLAY: char = '\u{eb2c}';
pub(crate) const RUN_ALL: char = '\u{eb9e}';
pub(crate) const STOP: char = '\u{ead7}';
pub(crate) const EXPORT: char = '\u{ebac}';
pub(crate) const LAYOUT_SIDEBAR_RIGHT: char = '\u{ebf1}';
pub(crate) const MENU: char = '\u{eb94}';
pub(crate) const PASS: char = '\u{eba4}';
pub(crate) const ERROR: char = '\u{ea87}';
pub(crate) const CIRCLE_SLASH: char = '\u{eabd}';
pub(crate) const LOADING: char = '\u{eb19}';
pub(crate) const FILTER: char = '\u{eaf1}';
pub(crate) const SCREEN_FULL: char = '\u{eb4c}';
pub(crate) const SCREEN_NORMAL: char = '\u{eb4d}';
pub(crate) const CHECK: char = '\u{eab2}';
pub(crate) const DISCARD: char = '\u{eae2}';
pub(crate) const CLOSE: char = '\u{ea76}';
pub(crate) const REFRESH: char = '\u{eb37}';
pub(crate) const COLLAPSE_ALL: char = '\u{eac5}';
pub(crate) const SEARCH: char = '\u{ea6d}';
pub(crate) const ADD: char = '\u{ea60}';
pub(crate) const KEY: char = '\u{eb11}';
pub(crate) const LINK: char = '\u{eb15}';
pub(crate) const EYE: char = '\u{ea70}';
pub(crate) const UNLOCK: char = '\u{eb74}';

/// Every glyph above.
#[cfg(test)]
pub(crate) const ALL: &[char] = &[PLAY, RUN_ALL, STOP, EXPORT, LAYOUT_SIDEBAR_RIGHT, MENU, PASS, ERROR, CIRCLE_SLASH, LOADING, FILTER, SCREEN_FULL, SCREEN_NORMAL, CHECK, DISCARD, CLOSE, REFRESH, COLLAPSE_ALL, SEARCH, ADD, KEY, LINK, EYE, UNLOCK];
