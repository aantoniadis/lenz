// Windows: no console window beside the app; see `lenz_content::console`.
#![cfg_attr(windows, windows_subsystem = "windows")]

/// Freed blocks of 1 MiB and up leave the process at once instead of staying in libmalloc's cache.
#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOCATOR: lenz::large_blocks::LargeBlocks = lenz::large_blocks::LargeBlocks;

fn main() -> std::process::ExitCode {
    lenz_content::console::attach_parent();
    lenz_content::launch_path::extend(&[]);
    lenz::gui::run()
}
