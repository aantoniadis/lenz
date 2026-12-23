//! Filesystem notifications, coalesced: a burst of events (an editor's save, an agent's rewrite, a checkout) becomes
//! one change set after a short quiet period. Renames that the platform reports as one event keep both paths, so a
//! move can be confirmed by file identity; nothing is guessed from names or content.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use notify::{
    EventKind, RecursiveMode, Watcher as _,
    event::{ModifyKind, RenameMode},
};

/// How long the watcher waits for a burst to settle.
pub const SETTLE: Duration = Duration::from_millis(50);
/// A continuous burst still reports at least this often.
pub const BURST_REPORT: Duration = Duration::from_secs(1);
/// Folders watched at most; beyond it the reader relies on rechecks (focus, Reload) and says so.
pub const MAX_WATCHED: usize = 8192;

/// One coalesced burst.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub paths: BTreeSet<PathBuf>,
    /// Newly registered folders: check for missed changes without treating every file as rewritten.
    pub registered: BTreeSet<PathBuf>,
    /// Renames reported with both ends, oldest first.
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// The platform dropped events or failed: everything must be rechecked.
    pub overflow: bool,
    /// Something was created, removed or renamed (not only rewritten): the project inventory may differ.
    pub structure: bool,
}

impl Change {
    /// Whether `path` itself, or a directory above it, changed.
    pub fn touches(&self, path: &Path) -> bool {
        self.overflow || path.ancestors().any(|p| self.paths.contains(p) || self.registered.contains(p))
    }

    fn merge(&mut self, event: notify::Result<notify::Event>) {
        let event = match event {
            Ok(e) => e,
            Err(_) => return self.overflow = true,
        };
        if event.info() == Some("reader-watch-registration") {
            self.registered.extend(event.paths);
            return;
        }
        if event.need_rescan() {
            self.overflow = true;
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return; // reading a file (the reader's own reads included) changes nothing
        }
        if matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) | EventKind::Any | EventKind::Other) {
            self.structure = true;
        }
        if let (EventKind::Modify(ModifyKind::Name(RenameMode::Both)), [from, to]) = (&event.kind, event.paths.as_slice()) {
            self.moves.push((from.clone(), to.clone()));
        }
        self.paths.extend(event.paths);
    }
}

/// Folders to watch, watched folders that went away (their platform watch with them), and where to say the
/// registration is done.
type Request = (BTreeSet<PathBuf>, BTreeSet<PathBuf>, Option<mpsc::Sender<()>>);

/// Paths reported removed or renamed away since the last [`Watcher::set`]: a watched folder among them lost its
/// platform watch, and must be registered again if it comes back (a checkout writes it anew).
type Gone = Arc<Mutex<BTreeSet<PathBuf>>>;

/// The paths `event` says no longer exist where they were.
fn gone_paths(event: &notify::Event) -> &[PathBuf] {
    match (&event.kind, event.paths.as_slice()) {
        (EventKind::Modify(ModifyKind::Name(RenameMode::Both)), [from, ..]) => std::slice::from_ref(from),
        (EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From | RenameMode::Any)), paths) => paths,
        _ => &[],
    }
}

/// macOS keeps every watched folder open, thousands in a large project, and one watch there reports the whole tree below
/// it anyway. So only the outermost folders are watched, and events from folders nobody asked for are dropped.
const COVER: bool = cfg!(target_os = "macos");

/// The folders of `wanted` that are in no other: a path sorts right before those below it.
fn outermost(wanted: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let mut outer: Vec<&PathBuf> = Vec::new();
    for path in wanted {
        if !outer.last().is_some_and(|o| path.starts_with(o)) { outer.push(path); }
    }
    outer.into_iter().cloned().collect()
}

/// `wanted` as events name them: the platform may report a folder's real path rather than the one asked for.
fn reported(wanted: &BTreeSet<PathBuf>, outer: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let mut all = wanted.clone();
    for from in outer {
        let Ok(real) = from.canonicalize() else { continue };
        if real != *from { all.extend(wanted.iter().filter_map(|w| Some(real.join(w.strip_prefix(from).ok()?)))); }
    }
    all
}

/// Whether `event` concerns a folder in `wanted`: the folder, an entry of it or, when events were lost, a folder above it.
fn concerns(event: &notify::Event, wanted: &BTreeSet<PathBuf>) -> bool {
    event.paths.is_empty() || event.paths.iter().any(|p| {
        wanted.contains(p) || p.parent().is_some_and(|d| wanted.contains(d))
            || event.need_rescan() && wanted.range(p.clone()..).next().is_some_and(|w| w.starts_with(p))
    })
}

/// Watches a set of folders (each non-recursively); changes arrive coalesced through `send`. Registration runs on
/// the watcher's own thread, so a large set never blocks the caller.
pub struct Watcher {
    /// Requests for the registration thread: the folders to watch (latest wins), and where to say it is done.
    requests: Option<mpsc::Sender<Request>>,
    last: BTreeSet<PathBuf>,
    gone: Gone,
}

impl Watcher {
    /// `send` gets each coalesced change and returns `false` once nobody listens. Without a platform watcher, the
    /// reader still rechecks on focus and Reload.
    pub fn new(send: impl Fn(Change) -> bool + Send + 'static) -> Self { Self::start(send, COVER) }

    fn start(send: impl Fn(Change) -> bool + Send + 'static, cover: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let inside = Arc::new(Mutex::new(BTreeSet::new()));
        let asked = inside.clone();
        let missed = tx.clone();
        let gone = Gone::default();
        let removed = gone.clone();
        let Ok(mut inner) = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if cover && let Ok(event) = &e && asked.lock().is_ok_and(|asked| !concerns(event, &asked)) { return; }
            // noted before the change is delivered, so the rescan it starts registers the folder again
            if let Ok(event) = &e && !gone_paths(event).is_empty() && let Ok(mut gone) = removed.lock() {
                gone.extend(gone_paths(event).iter().cloned());
            }
            let _ = tx.send(e);
        }) else {
            return Self { requests: None, last: BTreeSet::new(), gone };
        };
        if std::thread::Builder::new().name("reader-watch".into()).spawn(move || coalesce(&rx, &send)).is_err() {
            return Self { requests: None, last: BTreeSet::new(), gone };
        }
        let (requests, wanted) = mpsc::channel::<Request>();
        let registered = std::thread::Builder::new().name("reader-watch-set".into()).spawn(move || {
            let mut watched = BTreeSet::new();
            let mut covered = BTreeSet::new();
            while let Ok((mut want, mut lost, mut done)) = wanted.recv() {
                let mut waiting = Vec::new();
                while let Ok((newer, newer_lost, newer_done)) = wanted.try_recv() {
                    waiting.extend(done.take());
                    lost.extend(newer_lost);
                    (want, done) = (newer, newer_done); // only the latest set matters
                }
                // the platform dropped these watches with their folders: forget them, so a folder back at the same
                // path is watched anew
                for p in lost {
                    if watched.remove(&p) { let _ = inner.unwatch(&p); }
                    covered.remove(&p);
                }
                let mut added = Vec::new();
                let mode = if cover { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
                if cover {
                    let outer = outermost(&want);
                    if let Ok(mut inside) = inside.lock() { *inside = reported(&want, &outer); }
                    added.extend(want.difference(&covered).cloned());
                    covered = std::mem::replace(&mut want, outer);
                }
                for p in watched.difference(&want) {
                    let _ = inner.unwatch(p);
                }
                let mut now = BTreeSet::new();
                for p in want {
                    if watched.contains(&p) {
                        now.insert(p);
                    } else if inner.watch(&p, mode).is_ok() {
                        if !cover { added.push(p.clone()); }
                        now.insert(p);
                    }
                }
                watched = now;
                // Check for changes between discovery and registration without claiming a directory rewrite.
                if !added.is_empty() {
                    let event = notify::Event::new(EventKind::Modify(ModifyKind::Any)).set_info("reader-watch-registration");
                    let _ = missed.send(Ok(added.into_iter().fold(event, notify::Event::add_path)));
                }
                for d in waiting.into_iter().chain(done) {
                    let _ = d.send(());
                }
            }
        });
        Self { requests: registered.ok().map(|_| requests), last: BTreeSet::new(), gone }
    }

    pub fn available(&self) -> bool {
        self.requests.is_some()
    }

    /// Register a few immediately needed folders without dropping the inventory's existing watches.
    pub(crate) fn include(&mut self, wanted: BTreeSet<PathBuf>) -> bool {
        if wanted.is_subset(&self.last) && self.gone.lock().is_ok_and(|g| g.is_empty()) { return true; }
        self.set(self.last.union(&wanted).cloned().collect())
    }

    /// Watch exactly `wanted` (at most [`MAX_WATCHED`]; returns whether all fit). Folders that cannot be watched now
    /// (missing) are retried with the next different set.
    pub fn set(&mut self, mut wanted: BTreeSet<PathBuf>) -> bool {
        let all = wanted.len() <= MAX_WATCHED;
        while wanted.len() > MAX_WATCHED {
            wanted.pop_last();
        }
        // watched folders under a path removed or renamed away since the last set
        let gone = self.gone.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
        let lost: BTreeSet<PathBuf> = if gone.is_empty() { BTreeSet::new() } else {
            self.last.iter().filter(|l| l.ancestors().any(|a| gone.contains(a))).cloned().collect()
        };
        if (wanted != self.last || !lost.is_empty()) && let Some(r) = &self.requests {
            // A few new folders (an opened file's) are registered before returning, so a change right after opening
            // is not missed; a large inventory registers in the background.
            let few = wanted.difference(&self.last).count() + lost.len() <= 64;
            let (done, registered) = mpsc::channel();
            let _ = r.send((wanted.clone(), lost, few.then_some(done)));
            if few {
                let _ = registered.recv_timeout(Duration::from_millis(200));
            }
            self.last = wanted;
        }
        all
    }
}

fn coalesce(rx: &mpsc::Receiver<notify::Result<notify::Event>>, send: &impl Fn(Change) -> bool) {
    while let Ok(first) = rx.recv() {
        let mut change = Change::default();
        change.merge(first);
        let started = Instant::now();
        let mut deadline = started + SETTLE;
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(e) => {
                    change.merge(e);
                    // Quiet for SETTLE, or a second into a continuous burst, whichever comes first.
                    deadline = (Instant::now() + SETTLE).min(started + BURST_REPORT);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        if (!change.paths.is_empty() || !change.registered.is_empty() || change.overflow) && !send(change) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_outermost_folders_are_watched() {
        let set = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<BTreeSet<_>>();
        assert_eq!(outermost(&set(&["/p", "/p/a", "/p/a/b", "/p-other", "/p.x/y", "/q/r"])), set(&["/p", "/p-other", "/p.x/y", "/q/r"]));
        assert_eq!(outermost(&set(&[])), set(&[]));
    }

    /// The way of macOS, which works on every platform: one watch for the project, and nothing from its build output.
    #[test]
    fn one_watch_covers_a_project_without_its_unwatched_folders() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let (src, deep, target) = (root.join("src"), root.join("src/deep"), root.join("target/debug"));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut w = Watcher::start(move |c| tx.send(c).is_ok(), true);
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        w.set([root.clone(), src.clone(), deep.clone()].into());
        assert_eq!(next().registered, [root.clone(), src.clone(), deep.clone()].into());

        std::fs::write(target.join("out.o"), "built").unwrap();
        std::fs::write(deep.join("a.rs"), "one").unwrap();
        let change = next();
        assert!(change.paths.contains(&deep.join("a.rs")));
        assert!(!change.paths.iter().any(|p| p.starts_with(&target)), "{change:?}");

        // A new folder is reported, then watched once it is asked for.
        let new = src.join("new");
        std::fs::create_dir(&new).unwrap();
        assert!(next().touches(&new));
        w.set([root.clone(), src.clone(), deep.clone(), new.clone()].into());
        assert_eq!(next().registered, [new.clone()].into());
        std::fs::write(new.join("b.rs"), "two").unwrap();
        assert!(next().paths.contains(&new.join("b.rs")));

        // A folder no longer asked for is quiet.
        w.set([root.clone(), src.clone()].into());
        std::fs::write(deep.join("a.rs"), "three").unwrap();
        std::fs::write(src.join("c.rs"), "four").unwrap();
        let change = next();
        assert!(change.paths.contains(&src.join("c.rs")) && !change.paths.contains(&deep.join("a.rs")), "{change:?}");
    }

    #[test]
    fn lost_events_above_a_watched_folder_are_not_dropped() {
        let wanted: BTreeSet<PathBuf> = ["/p/src/deep".into()].into();
        let lost = |path: &str| notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan).add_path(path.into());
        assert!(concerns(&lost("/p/src"), &wanted) && concerns(&lost("/"), &wanted));
        assert!(!concerns(&lost("/p/target"), &wanted) && !concerns(&lost("/p/src/other"), &wanted));
        assert!(!concerns(&notify::Event::new(EventKind::Any).add_path("/p/src".into()), &wanted));
    }

    /// A path through a link: events may name the folder it stands for.
    #[cfg(unix)]
    #[test]
    fn a_project_opened_through_a_link_reports_its_changes() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().canonicalize().unwrap().join("real");
        std::fs::create_dir_all(real.join("src")).unwrap();
        let link = real.with_file_name("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let wanted: BTreeSet<PathBuf> = [link.clone(), link.join("src")].into();
        let all = reported(&wanted, &outermost(&wanted));
        assert_eq!(all, [link.clone(), link.join("src"), real.clone(), real.join("src")].into());
    }

    #[test]
    fn registration_does_not_hide_real_changes_in_the_same_burst() {
        let mut change = Change::default();
        change.merge(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Any)).set_info("reader-watch-registration").add_path("/project/app".into())));
        change.merge(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any))).add_path("/project/app/a.rb".into())));
        assert_eq!(change.registered, [PathBuf::from("/project/app")].into());
        assert_eq!(change.paths, [PathBuf::from("/project/app/a.rb")].into());
        assert!(change.touches(Path::new("/project/app/b.rb")));
        assert!(!change.touches(Path::new("/project/apple/b.rb")));
    }

    #[test]
    fn bursts_coalesce_and_renames_keep_both_ends() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut w = Watcher::new(move |c| tx.send(c).is_ok());
        assert!(w.available());
        assert!(w.set([dir.clone()].into()));
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().registered.contains(&dir));
        let a = dir.join("a.txt");
        for i in 0..20 {
            std::fs::write(&a, format!("{i}")).unwrap();
        }
        let change = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(change.touches(&a));
        // Twenty writes arrive as one or a few changes, not twenty.
        let mut more = 0;
        while rx.recv_timeout(SETTLE * 4).is_ok() {
            more += 1;
        }
        assert!(more < 5, "{more} extra changes");
        std::fs::rename(&a, dir.join("b.txt")).unwrap();
        let change = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(change.touches(&a) && change.touches(&dir.join("b.txt")));
        if cfg!(target_os = "linux") {
            assert_eq!(change.moves, [(a.clone(), dir.join("b.txt"))]);
            assert!(change.structure);
        }
    }

    #[test]
    fn a_folder_deleted_and_recreated_is_watched_again_by_the_same_set() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap();
        let (app, deep) = (dir.join("app"), dir.join("app/models"));
        std::fs::create_dir_all(&deep).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut w = Watcher::new(move |c| tx.send(c).is_ok());
        let folders: BTreeSet<PathBuf> = [dir.clone(), app.clone(), deep.clone()].into();
        assert!(w.set(folders.clone()));
        let drain = |rx: &mpsc::Receiver<Change>| { let mut all = Change::default(); while let Ok(c) = rx.recv_timeout(SETTLE * 6) { all.paths.extend(c.paths); all.registered.extend(c.registered); } all };
        assert!(drain(&rx).registered.contains(&deep));
        // a checkout that removes the folder and writes it back (a new inode), before the inventory saw it missing
        std::fs::remove_dir_all(&app).unwrap();
        std::fs::create_dir_all(&deep).unwrap();
        drain(&rx);
        // the rescan finds the same folders: they are registered again, and their new files are seen
        assert!(w.set(folders.clone()));
        assert!(drain(&rx).registered.is_superset(&[app.clone(), deep.clone()].into()), "registered again");
        std::fs::write(deep.join("user.rb"), "class User; end\n").unwrap();
        assert!(drain(&rx).touches(&deep.join("user.rb")), "a later file in the recreated folder is seen");
        // an opened file's folder (include) is registered again too
        std::fs::remove_dir_all(&app).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        drain(&rx);
        assert!(w.include([app.clone()].into()));
        drain(&rx);
        std::fs::write(app.join("a.rb"), "a").unwrap();
        assert!(drain(&rx).touches(&app.join("a.rb")));
    }

    #[test]
    fn a_continuous_burst_still_reports_every_second() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut w = Watcher::new(move |c| tx.send(c).is_ok());
        w.set([dir.clone()].into());
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().registered.contains(&dir));
        let writer = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_millis(2500);
            let mut i = 0;
            while Instant::now() < until {
                std::fs::write(dir.join("hot.txt"), format!("{i}")).unwrap();
                i += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let first = rx.recv_timeout(Duration::from_millis(1800)).expect("a report within the burst");
        assert!(!first.paths.is_empty());
        assert!(!first.structure || first.paths.len() <= 2, "rewrites are not structural beyond the create");
        writer.join().unwrap();
    }
}
