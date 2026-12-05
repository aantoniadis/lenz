//! Where Cargo put this test run's profile output, for tests that build and start a workspace example (the fake
//! language server).
use std::path::{Path, PathBuf};

/// The profile directory (`target/debug`) holding `examples/`: Cargo before 1.100 puts a test binary in its `deps/`,
/// Cargo from 1.100 in its `build/<package>/<hash>/out/`.
pub fn dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.ancestors().skip(1).find(|d| d.file_name().is_some_and(|n| n == "deps" || n == "build")).and_then(Path::parent)
        .unwrap_or_else(|| panic!("no Cargo profile directory above {}", exe.display())).to_owned()
}
