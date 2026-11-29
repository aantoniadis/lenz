//! Write cases every platform shares, with nothing Unix-specific: they run on Windows too (natively, or a
//! cross-built test binary under Wine). The Unix module beside them covers permission bits, owners and symlinks.
use super::*;

fn no_temps(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".lenz~"))
}

fn exact(outcome: WriteOutcome) -> (Snapshot, TargetIdentity) {
    match outcome {
        WriteOutcome::Saved { snapshot, target } => (snapshot, target),
        other => panic!("expected a save, got {other:?}"),
    }
}

#[test]
fn a_text_save_replaces_the_file_and_stays_current() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt");
    fs::write(&path, "one\r\ntwo\r\n").unwrap();
    let before = file_key(&path).unwrap();
    let (snap, decoded) = Snapshot::read(&path, None).unwrap();
    assert_eq!(decoded.text, "one\r\ntwo\r\n");
    let next = write_text(&snap, "one\nthree\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one\r\nthree\r\n", "the file's CRLF endings are kept");
    assert_ne!(file_key(&path).unwrap(), before, "replaced through a temp, not written in place");
    assert!(!next.changed());
    write_text(&next, "four\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"four\r\n");
    assert!(no_temps(dir.path()));
}

#[test]
fn an_exact_save_keeps_identity_checks_working() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e.txt");
    fs::write(&path, "a\n").unwrap();
    let (snap, target, _) = read_exact(&path, None).unwrap();
    assert_eq!((target.device, target.inode), file_key(&path).unwrap());
    let (snap, target) = exact(write_exact(&snap, &target, "b\n"));
    assert_eq!(fs::read(&path).unwrap(), b"b\n");
    assert_eq!((target.device, target.inode), file_key(&path).unwrap(), "the returned identity is the installed file's");
    // A same-content substitution is a different file: refused before anything is written.
    let other = dir.path().join("other.txt");
    fs::write(&other, "b\n").unwrap();
    fs::remove_file(&path).unwrap();
    fs::rename(&other, &path).unwrap();
    assert!(matches!(write_exact(&snap, &target, "c\n"), WriteOutcome::Rejected(WriteError::ChangedOnDisk)));
    assert_eq!(fs::read(&path).unwrap(), b"b\n");
    assert!(no_temps(dir.path()));
}

#[test]
fn a_change_on_disk_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.txt");
    fs::write(&path, "mine\n").unwrap();
    let (snap, target, _) = read_exact(&path, None).unwrap();
    let (text_snap, _) = Snapshot::read(&path, None).unwrap();
    fs::write(&path, "theirs\n").unwrap();
    assert_eq!(write_text(&text_snap, "new\n").unwrap_err(), WriteError::ChangedOnDisk);
    assert!(matches!(write_exact(&snap, &target, "new\n"), WriteOutcome::Rejected(WriteError::ChangedOnDisk)));
    assert_eq!(fs::read(&path).unwrap(), b"theirs\n");
}

#[test]
fn a_hard_linked_file_is_written_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    fs::write(&a, "old\n").unwrap();
    fs::hard_link(&a, &b).unwrap();
    let (snap, target, _) = read_exact(&a, None).unwrap();
    exact(write_exact(&snap, &target, "new, and longer\n"));
    assert_eq!(fs::read_to_string(&b).unwrap(), "new, and longer\n", "both names still share the file");
    assert_eq!(file_key(&a).unwrap(), file_key(&b).unwrap());
    let (snap, _) = Snapshot::read(&b, None).unwrap();
    write_text(&snap, "x\n").unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "x\n");
    // Raw replacement never falls back to writing in place.
    let read = read_exact_bytes(&a).unwrap();
    assert!(matches!(write_bytes_exact(&read.bytes_snapshot(), &read.target, b"raw"), WriteOutcome::Rejected(WriteError::Io(_))));
    assert_eq!(fs::read(&b).unwrap(), b"x\n");
    assert!(no_temps(dir.path()));
}

#[test]
fn a_read_only_file_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ro.txt");
    fs::write(&path, "keep\n").unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions.clone()).unwrap();
    if OpenOptions::new().write(true).open(&path).is_ok() { return; } // root ignores the permission
    assert_eq!(file_mode(&fs::metadata(&path).unwrap()) & 0o222, 0);
    let (snap, _) = Snapshot::read(&path, None).unwrap();
    assert!(matches!(write_text(&snap, "new\n"), Err(WriteError::Io(_))));
    assert!(matches!(put(&path, &Entry::File { bytes: b"new\n".to_vec(), mode: None }), Err(WriteError::Io(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), "keep\n");
    assert!(no_temps(dir.path()));
    #[allow(clippy::permissions_set_readonly_false)] // restores the fixture so the temp folder can be removed
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).unwrap();
}

#[test]
fn a_no_clobber_rename_moves_files_and_folders_but_never_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();
    assert_eq!(rename_noclobber(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
    let (src, empty) = (dir.path().join("src"), dir.path().join("empty"));
    fs::create_dir(&src).unwrap();
    fs::write(src.join("x"), b"x").unwrap();
    fs::create_dir(&empty).unwrap();
    assert_eq!(rename_noclobber(&src, &empty).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "an empty folder is not replaced");
    let moved = dir.path().join("moved");
    rename_noclobber(&src, &moved).unwrap();
    assert_eq!(fs::read(moved.join("x")).unwrap(), b"x");
    rename_noclobber(&a, &dir.path().join("c.txt")).unwrap();
    assert!(!a.exists());
}

#[test]
fn create_exact_never_replaces_and_returns_a_writable_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.txt");
    let (snap, target) = exact(create_exact(&path, "UTF-8", true, "hi\n"));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFhi\n");
    exact(write_exact(&snap, &target, "hello\n"));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFhello\n");
    assert!(matches!(create_exact(&path, "UTF-8", false, "again\n"), WriteOutcome::Rejected(WriteError::Io(_))));
    assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBFhello\n");
    assert!(no_temps(dir.path()));
}

#[test]
fn raw_bytes_replace_atomically_and_bounded_reads_cap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.zip");
    fs::write(&path, b"PK\x03\x04old").unwrap();
    let read = read_exact_bytes_bounded(&path, 1 << 20, &|| false).unwrap();
    assert_eq!(read.bytes(), b"PK\x03\x04old");
    assert!(read_exact_bytes_bounded(&path, 3, &|| false).is_err());
    let before = file_key(&path).unwrap();
    let (snap, target) = exact(write_bytes_exact(&read.bytes_snapshot(), &read.target, b"PK\x03\x04new\0\xff"));
    assert_eq!(fs::read(&path).unwrap(), b"PK\x03\x04new\0\xff");
    assert_ne!(file_key(&path).unwrap(), before);
    assert_eq!((target.device, target.inode), file_key(&path).unwrap());
    let mut source: &[u8] = b"streamed";
    exact(write_bytes_exact_from(&snap, &target, &mut source));
    assert_eq!(fs::read(&path).unwrap(), b"streamed");
    assert!(no_temps(dir.path()));
}

#[test]
fn delete_then_put_restores_a_file_and_put_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/d.txt");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"bytes\n").unwrap();
    let entry = delete(&path).unwrap();
    assert!(!path.exists());
    put(&path, &entry).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"bytes\n");
    put(&path, &Entry::File { bytes: b"other\n".to_vec(), mode: None }).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"other\n");
    let mut backup = tempfile::tempfile().unwrap();
    backup.write_all(b"from backup\n").unwrap();
    put_file_from(&path, &mut backup, file_mode(&fs::metadata(&path).unwrap())).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"from backup\n");
    remove_entry(&path).unwrap();
    put_file_from(&path, &mut backup, 0o644).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"from backup\n");
    assert!(no_temps(path.parent().unwrap()));
}

#[test]
fn private_files_and_folders_can_be_created() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("a/b");
    private_dir_builder().recursive(true).create(&nested).unwrap();
    let file = nested.join("p");
    private_file_options().write(true).create_new(true).open(&file).unwrap().write_all(b"x").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"x");
    #[cfg(unix)]
    assert_eq!((file_mode(&fs::metadata(&file).unwrap()), file_mode(&fs::metadata(&nested).unwrap())), (0o600, 0o700));
}

#[test]
fn git_link_targets_become_paths() {
    let target = git_link_target(b"../real/f.txt".to_vec()).unwrap();
    #[cfg(unix)]
    assert_eq!(target, Path::new("../real/f.txt"));
    #[cfg(windows)]
    assert_eq!(target, Path::new("..\\real\\f.txt"));
}
