//! Java's debugger, Microsoft's java-debug, as a plugin of Eclipse JDT LS. java-debug's own way of starting a session
//! opens a port to the whole network that takes requests from anyone, so Lenz adds a plugin of its own
//! (`java-debug/LenzDebug.java`): one session over a private socket of Lenz's, for the one program that connects to a
//! port of this computer.
use std::path::{Path, PathBuf};
use super::{Lane, PROVIDERS, Semantics, Server, Status, lsp, provider::{Provider, Settings}};
use crate::index_cache::{atomic_write, digest};
use serde_json::{Value, json};

/// Lenz's plugin, built from `java-debug/LenzDebug.java` by `java-debug/build.sh`.
const PLUGIN: &[u8] = include_bytes!("../../java-debug/lenz-java-debug.jar");
/// Its command.
const COMMAND: &str = "lenz.java.debug";
const NOT_LOADED: &str = "Eclipse JDT LS did not load java-debug: use Restart Language Server, or install version 0.53.1";

/// Lenz's plugin as a file, in the server's folder of the cache.
fn plugin(cache: &Path) -> PathBuf {
    cache.join("lenz-java-debug.jar")
}

/// The java-debug that `provider`'s settings name, if it is there.
pub(super) fn set(provider: &Provider, settings: &Settings) -> Option<PathBuf> {
    settings.providers.get(provider.id)?.debugger.clone().filter(|jar| provider.id == "jdtls" && jar.is_file())
}

/// The java-debug that JDT LS loads, or how to get it.
pub(crate) fn jar(settings: &Settings) -> Result<PathBuf, String> {
    PROVIDERS.iter().find(|p| p.id == "jdtls").and_then(|jdtls| set(jdtls, settings)).ok_or_else(|| NEEDED.into())
}

/// Adds java-debug (`jar`) and Lenz's plugin to the bundles that JDT LS loads, after the user's own.
pub(super) fn add_bundles(options: &mut Value, jar: &Path, cache: &Path) {
    if options.is_null() { *options = json!({}) }
    if let Some(bundles) = options.as_object_mut().map(|o| o.entry("bundles").or_insert_with(|| json!([]))).and_then(Value::as_array_mut) {
        bundles.extend([json!(jar), json!(plugin(cache))]);
    }
}

/// Writes the plugin and makes the folder where Eclipse keeps what it knows of its bundles. It does not see that a jar
/// changed under the same name, nor adds a plugin to a java-debug it knows already, so each pair of jars has its own.
pub(super) fn prepare(jar: &Path, cache: &Path) -> std::io::Result<PathBuf> {
    let plugin = plugin(cache);
    if !std::fs::read(&plugin).is_ok_and(|bytes| bytes == PLUGIN) { atomic_write(&plugin, &[PLUGIN])? }
    let both = digest(format!("{} {}", digest(&std::fs::read(jar)?), digest(PLUGIN)).as_bytes());
    let folder = cache.join(format!("debug-{}", both.get(..16).unwrap_or(&both)));
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Where the program to debug connects, and Eclipse's name for its project (empty: none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebuggerPort {
    pub port: u16,
    pub project: String,
}

const NEEDED: &str = "Debugging Java or Kotlin needs Microsoft's java-debug: Install Language Server… gets it, in a Java file";

/// The answer to [`Semantics::open_debugger`].
pub fn port(answer: Result<Value, String>) -> Result<DebuggerPort, String> {
    // JDT LS does not list the commands of its plugins, and says that it has no such command.
    let answer = answer.map_err(|why| if why.contains("No delegateCommandHandler") { NOT_LOADED.to_owned() } else { why })?;
    let port = answer["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0).ok_or("Eclipse JDT LS gave the debugger no port")?;
    Ok(DebuggerPort { port, project: answer["project"].as_str().unwrap_or_default().to_owned() })
}

impl Semantics {
    /// Opens a program's debugger in the JDT LS of the project that holds `file` (or folder): it connects to `socket`, and the
    /// answer comes as a reply in the lane [`Lane::Debugger`] of `request`, for [`port`]. `Err` says what is needed first.
    pub fn open_debugger(&mut self, file: &Path, socket: &Path, request: u64) -> Result<(), &'static str> {
        let jdtls = |s: &&mut Server| PROVIDERS.get(s.key.provider).is_some_and(|p| p.id == "jdtls") && file.starts_with(&s.key.root);
        if PROVIDERS.iter().find(|p| p.id == "jdtls").is_some_and(|p| self.settings.disabled(p, self.browse.as_deref())) {
            return Err("Java and Kotlin are debugged through Eclipse JDT LS: use Enable Language Server for This Folder first");
        }
        let set = self.settings.providers.get("jdtls").is_some_and(|p| p.debugger.is_some());
        if !self.servers.iter_mut().any(|s| jdtls(&s)) {
            if !set { return Err(NEEDED); }
            // Only a Java file starts it by itself.
            return Err(if self.start_for(file).is_some() { "Java and Kotlin are debugged through Eclipse JDT LS, which starts now: debug again when it is ready" } else { "Java and Kotlin are debugged through Eclipse JDT LS: open a Java file to start it" });
        }
        let server = self.servers.iter_mut().filter(jdtls).max_by_key(|s| s.key.root.components().count())
            .ok_or("Java and Kotlin are debugged through Eclipse JDT LS: open a Java file to start it")?;
        match &server.status {
            Status::Restricted(_) => return Err("Java and Kotlin are debugged through Eclipse JDT LS, which runs only in a folder you trust"),
            Status::Missing(_) => return Err("Java and Kotlin are debugged through Eclipse JDT LS, which is not installed: Install Language Server… says how to get it, in a Java file"),
            Status::Failed(_) => return Err("Java and Kotlin are debugged through Eclipse JDT LS, which stopped: use Restart Language Server"),
            _ if !set => return Err(NEEDED),
            Status::Ready => {}
            // Work that a server which was ready does now and then.
            Status::Indexing(_) if server.reindexing.is_some() => {}
            _ => return Err("Eclipse JDT LS is still starting: debug again when it is ready"),
        }
        // Now, whatever text is still to be sent: it asks nothing about it.
        server.request_now(Lane::Debugger(request), "workspace/executeCommand", json!({ "command": COMMAND, "arguments": [socket, lsp::file_uri(file)] }), request)
            .map_err(|_| "Java and Kotlin are debugged through Eclipse JDT LS, which stopped: use Restart Language Server")?;
        server.debugged.insert(request);
        Ok(())
    }

    /// Queues the JDT LS of the build that holds `file`, in the opened folder.
    fn start_for(&mut self, file: &Path) -> Option<()> {
        let (index, provider) = PROVIDERS.iter().enumerate().find(|(_, p)| p.id == "jdtls")?;
        let browse = self.browse.clone().filter(|b| file.starts_with(b))?;
        let root = self.settings.root_override(provider, Some(&browse), file).or_else(|| (provider.root)(file, Some(&browse), None))?;
        let launch = self.settings.launch_in(provider, &root, self.trusted(&root));
        self.queue(super::Key { provider: index, root, launch }, file.to_owned());
        Some(())
    }

    #[cfg(test)]
    pub fn debugs_java(&self) -> bool { self.servers.iter().any(|s| s.status == Status::Ready && PROVIDERS[s.key.provider].id == "jdtls") }

    /// The class a frame of `request`'s program is in, whose source its JDT LS gives.
    pub fn debugged_source(&self, request: u64, uri: &str) -> Option<super::VirtualSource> {
        let server = self.servers.iter().find(|s| s.debugged.contains(&request))?;
        Some(super::VirtualSource { uri: uri.into(), provider: super::PROVIDERS.get(server.key.provider)?.name, session: server.session })
    }

    /// The program of `request` is over: nothing more is asked for it, and it no longer keeps its server from being idle.
    pub fn close_debugger(&mut self, request: u64) {
        for s in &mut self.servers { s.debugged.remove(&request); }
        self.cancel_lane(Lane::Debugger(request));
    }
}

/// A JDT LS that is no process, only what it is sent.
#[cfg(test)]
pub(crate) struct StandIn {
    pub(crate) session: u64,
    inbox: async_channel::Receiver<super::Outgoing>,
}

#[cfg(test)]
impl StandIn {
    /// The messages it was sent since.
    pub(crate) fn sent(&self) -> Vec<Value> {
        std::iter::from_fn(|| self.inbox.try_recv().ok()).filter_map(|o| match o { super::Outgoing::Message(m) => Some(m), _ => None }).collect()
    }
}

#[cfg(test)]
impl Semantics {
    /// A JDT LS in `status` for `root`.
    pub(crate) fn stand_in(&mut self, root: &Path, status: Status) -> StandIn {
        let provider = PROVIDERS.iter().position(|p| p.id == "jdtls").unwrap();
        self.servers.retain(|s| s.key.root != root);
        let launch = super::provider::Launch { executable: "/nonexistent".into(), args: Vec::new(), env: Vec::new(), trusted: None, lacks: None };
        let session = self.queue(super::Key { provider, root: root.to_owned(), launch }, root.join("A.java"));
        self.queued.clear();
        let server = self.servers.iter_mut().find(|s| s.session == session).unwrap();
        server.status = status;
        StandIn { session, inbox: server.inbox.take().unwrap() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantics::*;
    use std::sync::Arc;

    /// The jar that Lenz ships names the source it was built from: a changed source needs `java-debug/build.sh`.
    #[test]
    fn the_shipped_plugin_is_made_from_its_source() {
        let read = |name: &str| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("java-debug").join(name)).unwrap();
        let zip = lenz_archive::Index::open(lenz_archive::Kind::Zip, PLUGIN.into(), Default::default(), &|| false).unwrap();
        let text = |name: &str| zip.members().iter().find(|m| m.path.as_deref() == Some(name)).map(|m| String::from_utf8(zip.read_member(m.id, &|| false).unwrap()).unwrap());
        let manifest = text("META-INF/MANIFEST.MF").unwrap().replace("\r\n ", "");
        assert!(manifest.contains(&format!("Lenz-Source: {}\r\n", crate::index_cache::digest(&read("LenzDebug.java")))), "run java-debug/build.sh: {manifest}");
        for line in String::from_utf8(read("MANIFEST.MF")).unwrap().lines() { assert!(manifest.contains(line), "{line}: {manifest}") }
        assert_eq!(text("fragment.xml").unwrap().into_bytes(), read("fragment.xml"));
    }

    /// A Java server in `status` for `/project`.
    fn served(dir: &Path, status: Status) -> (Semantics, StandIn) {
        std::fs::write(dir.join("providers.json"), r#"{"providers":{"jdtls":{"debugger":"/java-debug.jar"}}}"#).unwrap();
        let mut semantics = Semantics::new(dir.join("providers.json"), dir.join("cache"), IDLE, Arc::new(std::time::Instant::now));
        let server = semantics.stand_in(Path::new("/project"), status);
        (semantics, server)
    }

    /// The debugger's first answer takes seconds: typing, other questions and another program's request in that time
    /// neither hold it back nor cancel it.
    #[test]
    fn a_debugger_request_outlives_other_questions() {
        let dir = tempfile::tempdir().unwrap();
        let (mut semantics, server) = served(dir.path(), Status::Ready);
        // Text typed and not yet sent, which other questions wait for.
        let doc = Arc::new(Document::decode(PathBuf::from("/project/A.java"), 1, b"class A {}\n"));
        semantics.servers[0].desired.insert(doc.source().to_path_buf(), doc);
        semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/one"), 7).unwrap();
        semantics.open_debugger(Path::new("/project/B.java"), Path::new("/run/two"), 8).unwrap();
        let asked = server.sent();
        assert_eq!(asked.iter().map(|m| (&m["method"], &m["params"])).collect::<Vec<_>>(), [
            (&json!("workspace/executeCommand"), &json!({ "command": COMMAND, "arguments": ["/run/one", "file:///project/A.java"] })),
            (&json!("workspace/executeCommand"), &json!({ "command": COMMAND, "arguments": ["/run/two", "file:///project/B.java"] })),
        ]);
        for lane in [Lane::Foreground, Lane::Hover, Lane::Completion, Lane::Rename] { semantics.cancel_lane(lane) }
        semantics.cancel();
        assert_eq!(server.sent(), Vec::<Value>::new());
        let (tx, _rx) = async_channel::bounded(8);
        let answer = |semantics: &mut Semantics, n: usize, result: Value| {
            let mut m = json!({ "jsonrpc": "2.0", "id": asked[n]["id"] });
            m.as_object_mut().unwrap().extend(result.as_object().unwrap().clone());
            semantics.event(Event::Message { session: server.session, message: m }, &tx).replies.remove(0)
        };
        let two = answer(&mut semantics, 1, json!({ "error": { "message": "no such file" } }));
        assert_eq!((two.lane, port(two.result)), (Lane::Debugger(8), Err("Eclipse JDT LS failed: no such file".into())));
        let one = answer(&mut semantics, 0, json!({ "result": { "port": 40123, "project": "shop" } }));
        assert_eq!((one.lane, port(one.result)), (Lane::Debugger(7), Ok(DebuggerPort { port: 40123, project: "shop".into() })));
        for odd in [json!(null), json!({ "port": 0, "project": "" }), json!({ "port": 70000, "project": "" })] {
            assert_eq!(port(Ok(odd)), Err("Eclipse JDT LS gave the debugger no port".into()));
        }
        // Stop: only its own request is cancelled.
        semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/one"), 9).unwrap();
        semantics.close_debugger(9);
        assert_eq!(server.sent().iter().map(|m| m["method"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["workspace/executeCommand", "$/cancelRequest"]);
    }

    /// Each reason Java cannot be debugged yet says what to do.
    #[test]
    fn what_keeps_java_from_being_debugged_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let why = |status, file: &str| served(dir.path(), status).0.open_debugger(Path::new(file), Path::new("/run/s"), 1);
        let missing = Status::Missing("no".into());
        assert_eq!(why(Status::Ready, "/project/a/A.java"), Ok(()));
        assert_eq!(why(Status::Ready, "/other/A.java"), Err("Java and Kotlin are debugged through Eclipse JDT LS: open a Java file to start it"));
        assert_eq!(why(Status::Restricted("x"), "/project/A.java"), Err("Java and Kotlin are debugged through Eclipse JDT LS, which runs only in a folder you trust"));
        assert_eq!(why(missing, "/project/A.java"), Err("Java and Kotlin are debugged through Eclipse JDT LS, which is not installed: Install Language Server… says how to get it, in a Java file"));
        assert_eq!(why(Status::Failed("x".into()), "/project/A.java"), Err("Java and Kotlin are debugged through Eclipse JDT LS, which stopped: use Restart Language Server"));
        for status in [Status::Queued, Status::Starting, Status::Indexing("loading the workspace".into())] {
            assert_eq!(why(status, "/project/A.java"), Err("Eclipse JDT LS is still starting: debug again when it is ready"));
        }
        assert_eq!(port(Err(format!("Eclipse JDT LS failed: No delegateCommandHandler for {COMMAND}"))), Err("Eclipse JDT LS did not load java-debug: use Restart Language Server, or install version 0.53.1".into()));
        let (mut semantics, _server) = served(dir.path(), Status::Indexing("Building".into()));
        semantics.servers[0].reindexing = Some(std::time::Instant::now());
        assert_eq!(semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/s"), 1), Ok(()), "work of a server that was ready does not keep it");
        // In the opened folder, one is started.
        semantics.browse = Some("/kotlin".into());
        assert_eq!(semantics.open_debugger(Path::new("/kotlin/src/A.kt"), Path::new("/run/s"), 1), Err("Java and Kotlin are debugged through Eclipse JDT LS, which starts now: debug again when it is ready"));
        assert_eq!((semantics.servers.len(), &*semantics.servers[1].key.root), (2, Path::new("/kotlin")));
        assert_eq!(semantics.open_debugger(Path::new("/kotlin/src/A.kt"), Path::new("/run/s"), 1), Err("Eclipse JDT LS is still starting: debug again when it is ready"));
        semantics.browse = Some("/project".into());
        std::fs::write(dir.path().join("providers.json"), r#"{"providers":{"jdtls":{"disabled":["/project"]}}}"#).unwrap();
        semantics.reload();
        assert_eq!(semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/s"), 1), Err("Java and Kotlin are debugged through Eclipse JDT LS: use Enable Language Server for This Folder first"));
        std::fs::write(dir.path().join("providers.json"), "{}").unwrap();
        semantics.reload();
        assert_eq!(semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/s"), 1), Err("Debugging Java or Kotlin needs Microsoft's java-debug: Install Language Server… gets it, in a Java file"));
    }

    /// JDT LS stops when no Java file is open for ten minutes: not while it debugs a program.
    #[test]
    fn a_server_that_debugs_a_program_is_not_idle() {
        let dir = tempfile::tempdir().unwrap();
        let (mut semantics, server) = served(dir.path(), Status::Ready);
        let idle = |semantics: &mut Semantics| { let now = (semantics.clock)(); semantics.servers[0].touch(now); semantics.servers[0].idle_since.is_some() };
        semantics.servers[0].held = false;
        assert!(idle(&mut semantics));
        for n in [1, 2] {
            semantics.open_debugger(Path::new("/project/A.java"), Path::new("/run/s"), n).unwrap();
            let (tx, _rx) = async_channel::bounded(8);
            let id = server.sent()[0]["id"].clone();
            semantics.event(Event::Message { session: server.session, message: json!({ "jsonrpc": "2.0", "id": id, "result": { "port": 1, "project": "" } }) }, &tx);
        }
        assert!(!idle(&mut semantics));
        semantics.close_debugger(1);
        assert!(!idle(&mut semantics), "the other still runs");
        semantics.close_debugger(2);
        assert!(idle(&mut semantics));
    }
}
