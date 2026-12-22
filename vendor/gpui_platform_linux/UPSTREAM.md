# GPUI Linux transport patch

This directory is the published crate
[`gpui_platform_linux` 0.3.0](https://crates.io/crates/gpui_platform_linux/0.3.0) (from
[zed-industries/gpui](https://github.com/zed-industries/gpui), commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`), under
its Apache-2.0 license, with its published `Cargo.toml`. `LICENSE-APACHE` is retained here. The other GPUI crates come
from crates.io at the same version.

The source change is confined to the X11 compose policy and its client dispatch (`src/linux/x11.rs`,
`src/linux/x11/client.rs` and the added `src/linux/x11/compose.rs`): when Escape cancels an
XKB compose sequence, discard preedit, reset the compose state, notify the input
handler of cancellation, and consume that Escape. Without it the printable-key
fallback commits a spacing accent before the application receives Escape.
Unmatched printable keys keep their existing fallback. A test exercises a real
XKB compose table, Escape cancellation, the next composition, and printable
fallback; production private-X11 replays cover the actual window/input path.

The crate is excluded from Lenz's workspace members. On Linux/FreeBSD, `lenz-gpui`
tests include the exact shipping `x11/compose.rs` source with a test-only XKB
dependency, so its regression runs in the ordinary workspace test gate.

When updating GPUI, replace this directory with the new release of the crate, apply the change again, and drop it once
upstream cancellation has equivalent behavior. Do not modify a Cargo
cache checkout: release builds use this tracked copy through the workspace patch.
