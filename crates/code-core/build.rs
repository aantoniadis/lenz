use sha2::{Digest, Sha256};

/// `Cargo.lock` without the workspace's own version number (`release`, on its packages: the ones with no `source`):
/// every release changes it and no saved record. Dependencies, their versions and checksums all stay, and so does
/// the version of a vendored crate.
pub fn lock_inputs(lock: &str, release: &str) -> String {
    let version = format!("version = \"{release}\"");
    lock.split("[[package]]").flat_map(|package| {
        let own = !package.lines().any(|l| l.starts_with("source = "));
        let version = version.clone();
        package.lines().filter(move |l| !(own && *l == version)).chain(["[[package]]"])
    }).collect::<Vec<_>>().join("\n")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut hash = Sha256::new();
    // Parser dependencies, extraction and decoding all participate in persisted-record compatibility.
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    hash.update(lock_inputs(&std::fs::read_to_string("../../Cargo.lock")?, &std::env::var("CARGO_PKG_VERSION")?));
    for path in ["../content/src/highlight.rs", "../content/src/encoding.rs", "src/document.rs", "src/index.rs", "src/index_cache.rs", "build.rs"] {
        println!("cargo:rerun-if-changed={path}");
        hash.update(std::fs::read(path)?);
    }
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=LENZ_INDEX_EXTRACTOR={hex}");
    Ok(())
}
