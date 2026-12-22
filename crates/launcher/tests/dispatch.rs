// The fixture apps are shell scripts.
#![cfg(unix)]

use std::{
    ffi::OsString,
    fs,
    os::unix::{ffi::OsStringExt, fs::PermissionsExt},
    process::{Command, Stdio},
};

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new().prefix("lenz launcher ").tempdir().unwrap();
    // Write the executables from another process: a child forked by a parallel test would otherwise keep a writable
    // descriptor and make running them fail with ETXTBSY.
    let script = "#!/bin/sh\nprintf '%s\\0' \"$0\" \"$$\" \"$PWD\" \"$LENZ_LAUNCHER_TEST\" \"$@\"\nexit 37\n";
    let written = Command::new("/bin/sh")
        .args(["-c", r#"cp "$1" "$2/lenz" && for n in lenz-code lenz-code-tui lenz-diff lenz-diff-tui lenz-sql lenz-sql-tui; do printf '%s' "$3" > "$2/$n" && chmod 755 "$2/$n" || exit 1; done"#, "fixture"])
        .arg(env!("CARGO_BIN_EXE_lenz-launcher")).arg(dir.path()).arg(script)
        .status().unwrap();
    assert!(written.success());
    dir
}

/// macOS: Lenz Diff and Lenz SQL are in bundles of their own beside the launcher's, also through a symlink on `PATH`.
#[test]
fn apps_in_their_own_bundles_beside_the_launchers_are_found() {
    let dir = fixture();
    let moved = Command::new("/bin/sh")
        .args(["-ec", r#"cd "$1"; for app in Lenz "Lenz Diff" "Lenz SQL"; do mkdir -p "$app.app/Contents/MacOS"; done
            mv lenz-diff "Lenz Diff.app/Contents/MacOS"; mv lenz-sql "Lenz SQL.app/Contents/MacOS"; mv lenz lenz-* Lenz.app/Contents/MacOS
            ln -s Lenz.app/Contents/MacOS/lenz lenz"#, "bundles"])
        .arg(dir.path()).status().unwrap();
    assert!(moved.success());
    for (args, app) in [(vec![], "Lenz.app/Contents/MacOS/lenz-code"), (vec!["diff"], "Lenz Diff.app/Contents/MacOS/lenz-diff"),
        (vec!["sql"], "Lenz SQL.app/Contents/MacOS/lenz-sql"), (vec!["diff", "--tui"], "Lenz.app/Contents/MacOS/lenz-diff-tui")] {
        let output = Command::new(dir.path().join("lenz")).args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(37), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        let started = String::from_utf8(output.stdout).unwrap();
        assert!(started.split('\0').next().unwrap().ends_with(&format!("/{app}")), "{args:?}: {started}");
    }
}

#[test]
fn dispatch_preserves_arguments_directory_environment_pid_and_exit_status() {
    let dir = fixture();
    let cases: &[(&[&str], &str, &[&str])] = &[
        (&["a b.rs"], "lenz-code", &["a b.rs"]),
        (&["--tui"], "lenz-code-tui", &[]),
        (&["--tui", "--help"], "lenz-code-tui", &["--help"]),
        (&["--tui", "a b.rs"], "lenz-code-tui", &["a b.rs"]),
        (&["--tui", "diff"], "lenz-code-tui", &["diff"]),
        (&["--tui", "--tui"], "lenz-code-tui", &["--tui"]),
        (&["--tui", "--", "--tui"], "lenz-code-tui", &["--", "--tui"]),
        (&["--", "--tui"], "lenz-code", &["--", "--tui"]),
        (&["a.rs", "--tui"], "lenz-code", &["a.rs", "--tui"]),
        (&[""], "lenz-code", &[""]),
        (&["code"], "lenz-code", &["code"]),
        (&["log"], "lenz-code", &["log"]),
        (&["merge"], "lenz-code", &["merge"]),
        (&["./diff"], "lenz-code", &["./diff"]),
        (&["diff", "--no-index", "left", "right"], "lenz-diff", &["--no-index", "left", "right"]),
        (&["diff", "--tui", "merge", "base", "ours", "theirs", "result"], "lenz-diff-tui", &["merge", "base", "ours", "theirs", "result"]),
        (&["diff", "--name", "--tui", "left", "right"], "lenz-diff", &["--name", "--tui", "left", "right"]),
        (&["diff", "--tui", "--", "--tui"], "lenz-diff-tui", &["--", "--tui"]),
        (&["diff", "--", "--tui"], "lenz-diff", &["--", "--tui"]),
        (&["diff", "log", "--follow", "code"], "lenz-diff", &["log", "--follow", "code"]),
        (&["sql"], "lenz-sql", &[]),
        (&["sql", "--tui"], "lenz-sql-tui", &[]),
        (&["sql", "--help"], "lenz-sql", &["--help"]),
        (&["sql", "--tui", "--help"], "lenz-sql-tui", &["--help"]),
        (&["sql", "--", "--tui"], "lenz-sql", &["--", "--tui"]),
        (&["sql", "--tui", "--", "--tui"], "lenz-sql-tui", &["--", "--tui"]),
        (&["sql", "notes.sql", "--tui"], "lenz-sql", &["notes.sql", "--tui"]),
        (&["./sql"], "lenz-code", &["./sql"]),
        (&["--tui", "sql"], "lenz-code-tui", &["sql"]),
        (&["--tui", "./sql"], "lenz-code-tui", &["./sql"]),
        (&["diff", "sql"], "lenz-diff", &["sql"]),
        (&["--", "sql"], "lenz-code", &["--", "sql"]),
        (&[], "lenz-code", &[]),
    ];
    for (args, binary, forwarded) in cases {
        let mut args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut expected: Vec<OsString> = forwarded.iter().map(OsString::from).collect();
        let raw = OsString::from_vec(b"raw-\xff.rs".to_vec());
        if !expected.is_empty() {
            args.push(raw.clone());
            expected.push(raw);
        }
        let child = Command::new(dir.path().join("lenz"))
            .args(args).current_dir(dir.path()).env("LENZ_LAUNCHER_TEST", "preserved")
            .stdout(Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(37), "{binary}: dispatch must preserve exit status");
        let fields: Vec<_> = out.stdout.strip_suffix(&[0]).unwrap().split(|&b| b == 0).map(|b| OsString::from_vec(b.to_vec())).collect();
        assert_eq!(fields[0], dir.path().join(binary));
        assert_eq!(fields[1], pid.to_string().as_str(), "exec must preserve the launcher PID");
        assert_eq!(fields[2], dir.path().canonicalize().unwrap());
        assert_eq!(fields[3], "preserved");
        assert_eq!(&fields[4..], expected);
    }
}

#[test]
fn help_does_not_need_payloads_and_missing_or_unexecutable_payloads_fail_clearly() {
    let dir = fixture();
    fs::remove_file(dir.path().join("lenz-code")).unwrap();
    let run = |args: &[&str]| Command::new(dir.path().join("lenz")).args(args).output().unwrap();
    let out = run(&["--help"]);
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    for command in ["lenz [file-or-folder]", "lenz --tui [file-or-folder]", "lenz diff", "--tui", "lenz sql", "lenz sql --tui", "lenz ./sql"] { assert!(help.contains(command), "{command}"); }
    let out = run(&["a.rs"]);
    assert_eq!(out.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lenz-code"));
    fs::remove_file(dir.path().join("lenz-code-tui")).unwrap();
    let out = run(&["--tui", "a.rs"]);
    assert_eq!(out.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lenz-code-tui"));
    fs::set_permissions(dir.path().join("lenz-diff"), fs::Permissions::from_mode(0o644)).unwrap();
    let out = run(&["diff"]);
    assert_eq!(out.status.code(), Some(126));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lenz-diff"));
    fs::remove_file(dir.path().join("lenz-sql-tui")).unwrap();
    let out = run(&["sql", "--tui"]);
    assert_eq!(out.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lenz-sql-tui"));
}

#[test]
fn a_symlinked_launcher_runs_the_apps_beside_its_real_file() {
    // Homebrew and the macOS bundle put `lenz` on PATH as a symlink into the install directory.
    let dir = fixture();
    let bin = tempfile::Builder::new().prefix("lenz bin ").tempdir().unwrap();
    std::os::unix::fs::symlink(dir.path().join("lenz"), bin.path().join("lenz")).unwrap();
    for (args, binary) in [(&["a.rs"][..], "lenz-code"), (&["diff", "--tui"][..], "lenz-diff-tui"), (&["sql"][..], "lenz-sql"), (&["sql", "--tui"][..], "lenz-sql-tui")] {
        let out = Command::new(bin.path().join("lenz")).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(37), "{binary}: {}", String::from_utf8_lossy(&out.stderr));
        let first = out.stdout.split(|&b| b == 0).next().unwrap();
        assert_eq!(OsString::from_vec(first.to_vec()), dir.path().join(binary));
    }
}

#[test]
fn version_is_the_launchers_own_and_starts_no_app() {
    let dir = fixture();
    for flag in ["--version", "-V"] {
        let out = Command::new(dir.path().join("lenz")).arg(flag).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{flag}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), format!("lenz {}\n", env!("CARGO_PKG_VERSION")), "{flag}: no app ran");
    }
}
