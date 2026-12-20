//! The files an agent in Lenz's terminal finds Lenz by: for Claude Code a lock file where it looks for editors, and a plugin
//! folder with the reports, the tool and the skills, named by a variable of that terminal only; for pi an extension, named
//! when Lenz starts it. Their own settings stay as they are. All are private to the user and go with the window.
use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Folders, claude, pi};

const NAME: &str = "Lenz Code";
const PREFIX: &str = "lenz-claude-";
/// The skills both agents get: one function with the values of one case, and a change before it is made.
const SKILLS: [(&str, &str); 3] = [("skills/lenz-sketch", include_str!("lenz-sketch.md")), ("skills/lenz-plan", include_str!("lenz-plan.md")), ("skills/lenz-change", include_str!("lenz-change.md"))];
/// Seconds Claude Code waits for an answer to a report; Lenz answers within less.
const PATIENCE: u32 = 2;

/// Claude Code's settings folder and the place for Lenz's private folder, from the environment.
pub fn folders() -> Folders {
    let of = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    Folders {
        claude: of("CLAUDE_CONFIG_DIR").or_else(|| of("HOME").map(|home| home.join(".claude"))),
        runtime: of("XDG_RUNTIME_DIR").filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir),
    }
}

pub(super) fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|_| io::Error::other("no system randomness"))?;
    Ok(buffer.iter().map(|b| format!("{b:02x}")).collect())
}

fn private_folder(folder: &Path) -> io::Result<()> { std::fs::DirBuilder::new().mode(0o700).create(folder) }
fn private_file(file: &Path) -> io::Result<std::fs::File> { std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file) }

pub(super) struct Files { folder: PathBuf, claude: Option<PathBuf>, lock: std::sync::Mutex<Option<PathBuf>> }

impl Files {
    pub fn write(folders: &Folders, port: u16) -> io::Result<Files> {
        clean(folders);
        let folder = folders.runtime.join(format!("{PREFIX}{}-{}", std::process::id(), random_hex(4)?));
        private_folder(&folder)?;
        // From here on dropping it removes the folder.
        let files = Files { folder, claude: folders.claude.clone(), lock: Default::default() };
        let plugin = files.plugin();
        for new in ["", ".claude-plugin", "hooks", "skills", "skills/show"].into_iter().chain(SKILLS.map(|(folder, _)| folder)) { private_folder(&plugin.join(new))?; }
        let write = |name: &str, text: String| private_file(&plugin.join(name)).and_then(|mut f| f.write_all(text.as_bytes()));
        write(".claude-plugin/plugin.json", json!({ "name": "lenz", "version": env!("CARGO_PKG_VERSION"), "description": "Shows code in Lenz Code" }).to_string())?;
        write(".mcp.json", json!({ "mcpServers": { "lenz": { "type": "http", "url": format!("http://127.0.0.1:{port}/mcp"), "headers": { "Authorization": "Bearer ${LENZ_TOKEN}" } } } }).to_string())?;
        write("hooks/hooks.json", hooks(port).to_string())?;
        // A JSON string is a YAML one too.
        write("skills/show/SKILL.md", format!("---\nname: show\ndescription: {}\n---\n\nAnswer with the tool `{}` of the server `lenz`. Its description says how.\n", json!(claude::WHEN), claude::TOOL))?;
        for (folder, text) in SKILLS { write(&format!("{folder}/SKILL.md"), text.into())?; }
        // Not the skill `show`: its words are about Claude Code's tool, and pi has no names by plugin.
        private_file(&files.extension()).and_then(|mut f| f.write_all(pi::extension(port, &SKILLS.map(|(folder, _)| plugin.join(folder))).as_bytes()))?;
        Ok(files)
    }

    pub fn extension(&self) -> PathBuf { self.folder.join("lenz.js") }
    fn plugin(&self) -> PathBuf { self.folder.join("lenz") }

    pub fn env(&self, port: u16, token: &str) -> Vec<(OsString, OsString)> {
        let excepted = ["NO_PROXY", "no_proxy"].map(std::env::var_os);
        let [upper, lower] = excepted.clone();
        vec![
            ("NO_PROXY".into(), direct(excepted)),
            ("no_proxy".into(), direct([lower, upper])),
            ("CLAUDE_CODE_SSE_PORT".into(), port.to_string().into()),
            ("ENABLE_IDE_INTEGRATION".into(), "true".into()),
            ("LENZ_TOKEN".into(), token.into()),
            ("CLAUDE_CODE_PLUGIN_DIRS".into(), plugins(&self.plugin(), std::env::var_os("CLAUDE_CODE_PLUGIN_DIRS"))),
        ]
    }

    pub fn project(&self, root: Option<&Path>, port: u16, token: &str) -> io::Result<()> {
        let mut lock = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(root) = root else {
            return match lock.take() { Some(lock) => std::fs::remove_file(lock), None => Ok(()) };
        };
        // Lenz does not make a settings folder for a Claude Code that has none yet.
        let Some(claude) = self.claude.as_ref().filter(|c| c.is_dir()) else { return Ok(()) };
        let ide = claude.join("ide");
        if !ide.is_dir() { private_folder(&ide)?; }
        let (file, new) = (ide.join(format!("{port}.lock")), ide.join(format!("{port}.lock.{}", random_hex(4)?)));
        let text = json!({ "pid": std::process::id(), "workspaceFolders": [root.to_string_lossy()], "ideName": NAME, "transport": "ws", "authToken": token }).to_string();
        private_file(&new).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&new, &file)).inspect_err(|_| { let _ = std::fs::remove_file(&new); })?;
        *lock = Some(file);
        Ok(())
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(lock) = self.lock.get_mut().unwrap_or_else(|e| e.into_inner()).take() { let _ = std::fs::remove_file(lock); }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Our plugin folder before those the user names themselves.
pub(super) fn plugins(ours: &Path, theirs: Option<OsString>) -> OsString {
    let mut all = ours.as_os_str().to_owned();
    if let Some(theirs) = theirs.filter(|t| !t.is_empty()) { all.push(":"); all.push(theirs); }
    all
}

/// What a program asks without a proxy: what the user excepts, by the variable itself or else by its twin, and Lenz.
pub(super) fn direct(theirs: [Option<OsString>; 2]) -> OsString {
    let mut all = theirs.into_iter().flatten().find(|t| !t.is_empty()).unwrap_or_default();
    if all.to_string_lossy().split(',').any(|of| matches!(of.trim(), "*" | "127.0.0.1")) { return all; }
    if !all.is_empty() { all.push(","); }
    all.push("127.0.0.1");
    all
}

fn hooks(port: u16) -> Value {
    let report = json!([{ "type": "http", "url": format!("http://127.0.0.1:{port}/hook"), "headers": { "Authorization": "Bearer $LENZ_TOKEN" }, "allowedEnvVars": ["LENZ_TOKEN"], "timeout": PATIENCE }]);
    let mut hooks = serde_json::Map::new();
    for event in ["UserPromptSubmit", "Stop", "StopFailure", "Interrupt", "SessionEnd"] { hooks.insert(event.into(), json!([{ "hooks": report }])); }
    hooks.insert("PreToolUse".into(), json!([{ "matcher": "mcp__plugin_lenz_lenz__.*", "hooks": report }]));
    json!({ "hooks": hooks })
}

/// Removes what a Lenz that was killed left behind, and nothing of any other program.
fn clean(folders: &Folders) {
    let entries = |folder: &Path| folder.read_dir().into_iter().flatten().flatten();
    for entry in entries(&folders.runtime) {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(PREFIX)?.split_once('-')?.0.parse().ok());
        if pid.is_some_and(dead) && entry.file_type().is_ok_and(|t| t.is_dir()) { let _ = std::fs::remove_dir_all(entry.path()); }
    }
    let Some(claude) = &folders.claude else { return };
    for entry in entries(&claude.join("ide")).filter(|e| e.path().extension().is_some_and(|x| x == "lock")) {
        let Some(lock) = std::fs::read(entry.path()).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()) else { continue };
        if lock["ideName"] == NAME && lock["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok()).is_some_and(dead) { let _ = std::fs::remove_file(entry.path()); }
    }
}

fn dead(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return true };
    // SAFETY: signal 0 only asks whether the process exists.
    pid > 0 && unsafe { libc::kill(pid, 0) } == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}
