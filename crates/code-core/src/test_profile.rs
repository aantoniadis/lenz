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

/// The fake language server (the `fake_lsp` example). `scripts/run-tests.py` names the one its build made in
/// `LENZ_FAKE_LSP`; otherwise it is built here, once per test program, since a narrower `cargo test` does not build
/// examples. (Cargo selects other features for `-p code-core` than for the workspace, so that build is a second copy
/// of this crate and its dependencies.)
pub fn fake_lsp() -> PathBuf {
    static SERVER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    SERVER.get_or_init(|| {
        if let Some(built) = std::env::var_os("LENZ_FAKE_LSP") { return built.into(); }
        let profile = dir();
        let mut cargo = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo.args(["build", "-q", "--locked", "-p", "code-core", "--example", "fake_lsp"]).current_dir(env!("CARGO_MANIFEST_DIR"));
        if profile.ends_with("release") { cargo.arg("--release"); }
        assert!(cargo.status().is_ok_and(|s| s.success()), "building the fake server failed");
        profile.join(format!("examples/fake_lsp{}", std::env::consts::EXE_SUFFIX))
    }).clone()
}
