//! Each branch's chosen base (Change Base…), kept outside the repository in `$XDG_STATE_HOME/lenz/branch-bases.json`
//! and read by Lenz Diff and Lenz Code: `{"<shared git folder>": {"<branch, fully named>": "<base, fully named>"}}`.
//!
//! A save reads the file again, changes its one entry and renames a temporary file into place: the file is always
//! whole, but two apps saving in the same instant can lose one of the two choices (accepted; the title always names
//! the base used).
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

type Bases = BTreeMap<String, BTreeMap<String, String>>;

/// The file is small; anything larger is not Lenz's and is read as empty.
const LIMIT: u64 = 1 << 20;

#[derive(Clone, Debug)]
pub struct BranchBases {
    /// `None`: nothing is remembered (tests that don't ask for a file).
    file: Option<PathBuf>,
    /// Reads only: a check before another app (which forgets a gone base and says so) takes over.
    read_only: bool,
}

impl BranchBases {
    /// The file both apps share, under `$XDG_STATE_HOME` (else `~/.local/state`); relative values are ignored.
    pub fn shared() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .or_else(|| home.map(|h| h.join(".local/state")));
        Self { file: state.map(|s| s.join("lenz/branch-bases.json")), read_only: false }
    }
    pub fn at(file: PathBuf) -> Self {
        Self { file: Some(file), read_only: false }
    }
    /// Remembers nothing and writes nothing.
    pub fn none() -> Self {
        Self { file: None, read_only: false }
    }
    /// The same file, never written.
    pub fn read_only(&self) -> Self {
        Self { file: self.file.clone(), read_only: true }
    }

    fn read(&self) -> Bases {
        let Some(file) = &self.file else { return Bases::new() };
        let small = std::fs::metadata(file).is_ok_and(|m| m.len() <= LIMIT);
        small.then(|| std::fs::read(file).ok()).flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The base remembered for `branch` in the repository whose shared git folder is `repo`.
    pub fn base(&self, repo: &Path, branch: &str) -> Option<String> {
        self.read().get(&*repo.to_string_lossy())?.get(branch).cloned()
    }

    /// Remember `base` for `branch`, or forget it (`None`).
    pub fn remember(&self, repo: &Path, branch: &str, base: Option<&str>) -> Result<(), String> {
        let Some(file) = self.file.as_ref().filter(|_| !self.read_only) else { return Ok(()) };
        let mut bases = self.read();
        let key = repo.to_string_lossy().into_owned();
        match base {
            Some(base) => { bases.entry(key).or_default().insert(branch.to_string(), base.to_string()); }
            None => {
                if let Some(branches) = bases.get_mut(&key) { branches.remove(branch); if branches.is_empty() { bases.remove(&key); } }
            }
        }
        let dir = file.parent().ok_or("no folder for the branch bases")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = dir.join(format!(".branch-bases-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let result = (|| -> std::io::Result<()> {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
            f.write_all(&serde_json::to_vec_pretty(&bases)?)?;
            f.sync_all()?;
            std::fs::rename(&temp, file)
        })();
        let _ = std::fs::remove_file(&temp);
        result.map_err(|e| e.to_string())
    }
}

/// The base `branch` (fully named, or `HEAD`) counts its changes from, in the repository at `root`: `chosen`, else
/// the one remembered for the branch while it still names a commit, else the default base (see
/// [`crate::branches::resolve_base`] for the refusals). A remembered base that is gone is forgotten and named in the
/// second value, for a notice. Lenz Diff's Show Branch Changes and Lenz Code's comparisons and tests share this.
pub fn branch_base(root: &Path, branch: &str, chosen: Option<&str>, bases: &BranchBases) -> (Result<crate::branches::Base, String>, Option<String>) {
    let common = crate::branches::git_dir(root).ok().map(|gd| common_dir(&gd));
    let remembered = common.as_ref().filter(|_| chosen.is_none() && branch != "HEAD").and_then(|c| Some((c, bases.base(c, branch)?)));
    let mut gone = None;
    let chosen = chosen.map(str::to_string).or_else(|| match remembered {
        Some((_, r)) if crate::branches::verify_commit(root, &r).is_ok() => Some(r),
        Some((c, r)) => {
            let _ = bases.remember(c, branch, None);
            gone = Some(crate::branches::short_ref(&r).to_string());
            None
        }
        None => None,
    });
    (crate::branches::resolve_base(root, branch, chosen.as_deref()), gone)
}

/// The git folder every worktree of a repository shares (`git_dir`'s, for a linked worktree), resolved: what Lenz
/// keeps per repository is the same in each worktree.
pub fn common_dir(git_dir: &Path) -> PathBuf {
    let shared = std::fs::read_to_string(git_dir.join("commondir")).ok().map(|d| git_dir.join(d.trim()));
    let dir = shared.unwrap_or_else(|| git_dir.to_path_buf());
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_are_remembered_per_repository_and_branch_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/lenz/branch-bases.json");
        let (a, b) = (Path::new("/r/a/.git"), Path::new("/r/b/.git"));
        let store = BranchBases::at(file.clone());
        assert_eq!(store.base(a, "refs/heads/f"), None);
        store.remember(a, "refs/heads/f", Some("refs/heads/develop")).unwrap();
        store.remember(b, "refs/heads/f", Some("refs/heads/main")).unwrap();
        assert_eq!(store.base(a, "refs/heads/f").as_deref(), Some("refs/heads/develop"));
        assert_eq!(BranchBases::at(file.clone()).base(b, "refs/heads/f").as_deref(), Some("refs/heads/main"), "another app reads it");
        store.remember(a, "refs/heads/f", None).unwrap();
        assert_eq!(store.base(a, "refs/heads/f"), None);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("/r/a"), "an empty repository entry goes");
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(store.base(b, "refs/heads/f"), None, "a broken file reads as empty");
        store.remember(b, "refs/heads/g", Some("refs/heads/main")).unwrap();
        assert_eq!(store.base(b, "refs/heads/g").as_deref(), Some("refs/heads/main"), "and is replaced whole");
        assert!(BranchBases::none().remember(a, "x", Some("y")).is_ok() && BranchBases::none().base(a, "x").is_none());
        store.read_only().remember(b, "refs/heads/g", None).unwrap();
        assert_eq!(store.read_only().base(b, "refs/heads/g").as_deref(), Some("refs/heads/main"), "a read-only store reads and never writes");
        let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(leftovers.len(), 1, "no temporary file stays: {leftovers:?}");
    }

    #[test]
    fn interleaved_saves_keep_the_file_whole_and_the_later_choice() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("branch-bases.json");
        let (first, second) = (BranchBases::at(file.clone()), BranchBases::at(file.clone()));
        let repo = Path::new("/r/.git");
        // threads save at once, many times: the file stays whole and the last save is kept; an earlier choice of the
        // other thread can be lost (the accepted race)
        let handles: Vec<_> = [("refs/heads/x", first), ("refs/heads/y", second)].into_iter().map(|(branch, store)| {
            let repo = repo.to_path_buf();
            std::thread::spawn(move || for n in 0..50 { store.remember(&repo, branch, Some(&format!("refs/heads/b{n}"))).unwrap(); })
        }).collect();
        for h in handles { h.join().unwrap(); }
        let text = std::fs::read(&file).unwrap();
        let bases: Bases = serde_json::from_slice(&text).expect("whole");
        let kept = &bases["/r/.git"];
        assert!(kept.values().any(|v| v == "refs/heads/b49"), "the later save: {kept:?}");
        assert!(kept.keys().all(|k| k == "refs/heads/x" || k == "refs/heads/y"), "{kept:?}");
    }
}
