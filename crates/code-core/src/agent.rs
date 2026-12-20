//! What Claude Code in Lenz's terminal shows ([`canvas`], [`walk`]), checked against the project as the window has it: a
//! [`Workspace`] captured on the UI thread (the folder, the declaration index and the open documents' text) and read on a
//! worker. Nothing here writes; every path stays inside the project folder.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use lenz_agent::anchor::{Snapshot, project_path};

use crate::index::Indexed;
use crate::text::TextSnapshot;

pub mod canvas;
mod evidence;
pub mod value;
pub mod walk;

/// The largest file read from disk for a canvas.
const MAX_FILE_BYTES: u64 = 8 << 20;

/// The project as the session saw it.
pub(crate) struct Workspace {
    root: PathBuf,
    index: Vec<(Arc<str>, Arc<[Indexed]>)>,
    /// The open documents, which are read instead of their files.
    open: HashMap<Arc<str>, Arc<TextSnapshot>>,
}

impl Workspace {
    pub fn new(root: PathBuf, index: Vec<(Arc<str>, Arc<[Indexed]>)>, open: HashMap<Arc<str>, Arc<TextSnapshot>>) -> Self { Self { root, index, open } }

    /// Reads the project as it is on the disk, which is what a program outside Lenz knows of it.
    #[cfg(unix)]
    pub fn saved<R>(&mut self, read: impl FnOnce(&Self) -> R) -> R {
        let open = std::mem::take(&mut self.open);
        let found = read(self);
        self.open = open;
        found
    }
}

/// `Cart::add` and `cart.add` name `add`.
fn short_symbol(symbol: &str) -> &str {
    let cut = ["::", ".", "#", "->"].iter().filter_map(|sep| symbol.rfind(sep).map(|at| at + sep.len())).max().unwrap_or(0);
    symbol.get(cut..).filter(|s| !s.is_empty()).unwrap_or(symbol)
}

impl Snapshot for Workspace {
    fn text(&self, file: &str) -> Option<Arc<str>> {
        if let Some(open) = self.open.get(file) { return open.copy_range(0..open.len_bytes()).map(Arc::from); }
        let path = project_path(&self.root, file).ok()?;
        if std::fs::metadata(&path).ok().is_none_or(|meta| !meta.is_file() || meta.len() > MAX_FILE_BYTES) { return None; }
        let bytes = std::fs::read(&path).ok()?;
        if bytes.iter().take(8192).any(|b| *b == 0) && !bytes.starts_with(b"\xFF\xFE") && !bytes.starts_with(b"\xFE\xFF") { return None; }
        Some(match String::from_utf8(bytes) {
            Ok(text) => text.into(),
            Err(e) => lenz_content::encoding::decode(e.as_bytes(), None).text.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project folder with these files, as they are on the disk.
    pub(super) fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let names: Vec<Arc<str>> = files.iter().map(|(n, _)| Arc::from(*n)).collect();
        let mut index = crate::index::DeclIndex::new(crate::index::INDEX_BYTES);
        index.enqueue(names.iter().cloned(), true);
        for name in index.next_chunk() { index.add(name.clone(), crate::index::index_file(&root, &name, || true)); }
        let ws = Workspace::new(root, index.snapshot(), HashMap::new());
        (dir, ws)
    }

    const CART: &str = "class Cart\n  def add(item, qty)\n    @items << item * qty\n  end\nend\n";

    #[test]
    fn an_open_document_is_read_instead_of_its_file() {
        let (_d, mut ws) = project(&[("app/cart.rb", CART)]);
        assert_eq!(ws.text("app/cart.rb").as_deref(), Some(CART));
        let doc = crate::document::Document::decode(std::path::PathBuf::from("app/cart.rb"), 0, b"edited\n");
        ws.open.insert("app/cart.rb".into(), Arc::new(TextSnapshot::from_document(crate::text::BufferId(1), &doc)));
        assert_eq!(ws.text("app/cart.rb").as_deref(), Some("edited\n"));
        #[cfg(unix)]
        assert_eq!(ws.saved(|saved| saved.text("app/cart.rb")).as_deref(), Some(CART), "Claude Code knows the saved one");
        assert_eq!(ws.text("app/cart.rb").as_deref(), Some("edited\n"));
    }

    #[test]
    fn nothing_outside_the_project_is_read() {
        let (dir, ws) = project(&[("a.rb", CART), ("data.bin", "a\0b")]);
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "key").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        for file in ["../x.rb", "/etc/passwd", "link/secret.txt"] { assert_eq!(ws.text(file), None, "{file}"); }
        for file in ["", "gone.rb", "data.bin"] { assert_eq!(ws.text(file), None, "{file}"); }
        fn send<T: Send + Sync>() {}
        send::<Workspace>();
    }
}
