//! The built-in semantic providers: which languages each serves, how it is found and launched, how its
//! workspace root is resolved, and what it is known not to do. A small table, not a plugin system.

use std::path::{Path, PathBuf};

use lenz_content::highlight::Language;
use serde_json::{Value, json};

use crate::run_config::environment::{self, Home, Look, Takes, of_server};

pub struct Provider {
    /// Stable identity, also the settings key.
    pub id: &'static str,
    /// The name shown to the user.
    pub name: &'static str,
    pub languages: &'static [Language],
    /// The protocol `languageId` for a file of one of `languages`.
    pub language_id: fn(Language, &Path) -> &'static str,
    /// The executable looked up on `PATH` unless the settings name another.
    pub executable: &'static str,
    pub args: &'static [&'static str],
    /// How its version is found before it starts (else from its `initialize` answer, if it gives one).
    pub version: Version,
    /// The version the reader was tested with (a prefix of what it reports); others get a notice.
    pub tested: Option<&'static str>,
    /// What to do when it is missing.
    pub setup: &'static str,
    /// The workspace root for a source file under browsing root (if any), by this provider's own discovery
    /// rules (reads manifests: call off the UI thread), looking no higher than the last argument (see
    /// [`lookup_bound`]; `None`: the browsing root holding the file, else its own folder). `None`: it has no
    /// workspace.
    pub root: fn(&Path, Option<&Path>, Option<&Path>) -> Option<PathBuf>,
    /// Why a file has no workspace, with what to do.
    pub no_root: &'static str,
    /// Where files outside the project come from, by a path fragment: shown on them as their origin.
    pub origins: &'static [(&'static str, &'static str)],
    /// `initializationOptions` (the user's settings are merged over them).
    pub initialization: fn() -> Value,
    /// The `workspace/configuration` section its settings live under.
    pub config_section: &'static str,
    /// Client `capabilities.experimental` this provider understands.
    pub experimental: fn() -> Value,
    /// It reports readiness itself (rust-analyzer's `experimental/serverStatus`, JDT LS's `language/status`):
    /// busy until it says it is ready.
    pub reports_status: bool,
    /// The argument naming a server workspace-data folder, which the reader allocates in its cache per project
    /// and launch (JDT LS's `-data`); `None` when it keeps no such folder.
    pub workspace_data: Option<&'static str>,
    /// The documented request returning the text of a virtual (non-file) target, if the reader implements it.
    pub virtual_contents: Option<&'static str>,
    /// Known limits, as the user is told them.
    pub limits: &'static str,
    /// What the server runs of the project's own code (its build, its bundle, its plugins), as the folder-trust
    /// dialog says it. Not empty: it starts only in a folder the user trusts; elsewhere its status is [`RESTRICTED`].
    pub runs: &'static str,
    /// Variables its launch needs for workspace `root`, given its folder in the reader's cache, the executable found
    /// and the launch's own `env` (computed off the UI thread when it starts; the user's `env` wins). An error stops
    /// the launch.
    pub root_env: RootEnv,
    /// It is offered UTF-8 positions (else only UTF-16, for a server whose UTF-8 positions are wrong).
    pub utf8: bool,
    /// Arguments always passed before the launch's own (which settings may replace): what keeps it read-only and
    /// on stdio. Not part of the launch's identity (its data folder).
    pub fixed_args: &'static [&'static str],
    /// File kinds its project may hold that it does not index, and what that leaves out of its usages: said with
    /// its usages when the project has such files.
    pub blind_to: &'static [(&'static str, &'static str)],
    /// It relies on the client to report files changed on disk that it does not hold open (else it watches them
    /// itself, and is not told).
    pub watched_files: bool,
    /// Build files (by name) whose changes it is told about although it does not rely on the client for other files:
    /// JDT LS re-imports its project from them.
    pub build_files: &'static [&'static str],
    /// Extensions of files it navigates into that no provider reads (Ruby LSP's RBS signatures): their origin is
    /// this provider's.
    pub navigates: &'static [&'static str],
    /// A server script inside VS Code's built-in extensions (relative to an extensions folder), run with `node`
    /// when the executable is not on PATH and the settings name none.
    pub bundled: Option<&'static str>,
    /// Where its executable is for workspace `root` when the settings name none (else it is looked up on PATH); `Err`
    /// says why none can run.
    pub locate: Option<Locate>,
    /// Further `workspace/configuration` sections it reads besides `config_section`: each answered with the user's
    /// settings under that key, else an empty object when the flag says it needs one, else nothing (VS Code's HTML
    /// server stops validating a page when its `css` section is missing, and when its `js/ts` one is empty).
    pub sections: &'static [(&'static str, bool)],
    /// Text its server inserts after a typed character, asked through a request of its own.
    pub auto_insert: Option<AutoInsert>,
    /// Whether Enter asks its server for `textDocument/onTypeFormatting` edits (when it offers them for `\n`).
    /// Opt-in per provider: VS Code leaves format-on-type off, and servers that reformat the previous line on Enter
    /// (typescript-language-server, clangd) would rewrite text the user did not ask to format.
    pub formats_on_enter: bool,
    /// A request whose answer means the server has applied every text sent before it, for a server that applies
    /// text on another thread than it parses requests on (see `Server::pump_text`): questions wait for it.
    pub sync_barrier: Option<&'static str>,
    /// A request listing the bundle's gems and their folders (`[{ name, version, path }]`), asked once a session:
    /// Go to Definition then also finds declarations its index misses there by name (see `ruby_declarations`).
    pub dependencies: Option<&'static str>,
    /// The project environment its server analyses with, for workspace root, its settings (its configuration
    /// section) and the `PATH` it runs with: one line for Server Details, else why it must not start (the configured
    /// environment is missing, and the server would silently use another). Checked off the UI thread at launch.
    /// (yaml-language-server's line says where its schemas may come from.)
    pub environment: Option<Environment>,
    /// Notifications sent right after `initialized`, given its settings as initialized: what the server must know
    /// before it reads its first document (yaml-language-server asks Lenz for remote schemas, which Lenz refuses,
    /// instead of downloading them).
    pub registrations: fn(&Value) -> Vec<(&'static str, Value)>,
    /// A `workspace/configuration` section Lenz answers itself when the user's settings do not name it, for workspace
    /// root (yaml-language-server's `[yaml]` indent size, from the project's `.editorconfig`).
    pub computed: fn(&str, Option<&Path>) -> Option<Value>,
    /// Its settings as answered to `workspace/configuration`, given the workspace root (yaml-language-server's file
    /// globs anchored there).
    pub answer: fn(Value, Option<&Path>) -> Value,
    /// Its settings as the server receives them, in `initializationOptions` and every `workspace/configuration`
    /// answer: what Lenz does itself is withheld (bash-language-server never runs ShellCheck or shfmt).
    pub withheld: fn(Value) -> Value,
    /// Server capabilities Lenz does not use, serving them itself (bash-language-server's quick fixes and formatting
    /// come from Lenz's own ShellCheck and shfmt runs).
    pub ignores: &'static [&'static str],
}

/// A provider's own executable lookup: see [`Provider::locate`].
pub type Locate = fn(&Path, &Launch) -> Result<PathBuf, String>;

/// A provider's environment check: see [`Provider::environment`]. Its last argument is the opened folder the user
/// trusts, holding the workspace (`None`: the project's own programs must not run).
pub type Environment = fn(&Path, &Value, Option<&std::ffi::OsStr>, Option<&Path>) -> Result<String, String>;

/// A request asking a server what to insert at the caret after a typed character (VS Code's HTML server closes the
/// tag just opened: `html/autoInsert`). It answers a snippet, inserted as its own Undo step while the text and caret
/// are still those it was asked about.
pub struct AutoInsert {
    pub method: &'static str,
    /// The request's `kind`.
    pub kind: &'static str,
    /// The characters whose typing asks it.
    pub triggers: &'static [char],
    /// The boolean setting of its configuration section that turns it off when `false`.
    pub setting: &'static str,
}

/// JDT LS's JVM property keeping Eclipse metadata out of the project.
pub const JDT_NO_PROJECT_METADATA: &str = "--jvm-arg=-Djava.import.generatesMetadataFilesAtProjectRoot=false";

/// What a provider has unless its entry says otherwise.
const DEFAULT: Provider = Provider {
    id: "",
    name: "",
    languages: &[],
    language_id: |_, _| "plaintext",
    executable: "",
    args: &[],
    version: Version::Initialize,
    tested: None,
    setup: "",
    root: |_, _, _| None,
    no_root: "",
    origins: &[],
    initialization: || json!({}),
    config_section: "",
    experimental: || json!({}),
    reports_status: false,
    workspace_data: None,
    virtual_contents: None,
    limits: "",
    runs: "",
    root_env: |_, _, _, _, _| Ok(Vec::new()),
    utf8: true,
    watched_files: false,
    build_files: &[],
    navigates: &[],
    bundled: None,
    locate: None,
    fixed_args: &[],
    blind_to: &[],
    sections: &[],
    auto_insert: None,
    formats_on_enter: false,
    sync_barrier: None,
    dependencies: None,
    environment: None,
    registrations: |_| Vec::new(),
    computed: |_, _| None,
    answer: |settings, _| settings,
    withheld: |settings| settings,
    ignores: &[],
};

pub static PROVIDERS: [Provider; 14] = [
Provider {
    id: "rust-analyzer",
    name: "rust-analyzer",
    languages: &[Language::Rust],
    language_id: |_, _| "rust",
    executable: "rust-analyzer",
    args: &[],
    version: Version::Flag(&["--version"]),
    // Its builds name a commit: `rust-analyzer 1 (f8996691e9 2026-08-30)` (Arch `rust-analyzer 20260831-1`).
    // The official standalone releases report a number: 2026-08-31, of the same f8996691e9 commit, 0.3.3033, and
    // 2026-12-28, which Lenz installs, 0.3.3170.
    tested: Some("0.3.3170 or 0.3.3033 or f8996691e9"),
    setup: "Install it with `rustup component add rust-analyzer` (or your package manager) and make sure it is on PATH; Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: |file, browse, bound| rust_root(file, bound.or(browse)),
    no_root: "no Cargo.toml or rust-project.json encloses this file; set a workspace root",
    origins: &[("/.cargo/registry/", "a Cargo dependency"), ("/.cargo/git/", "a Cargo dependency"), ("/rustlib/src/", "the Rust standard library")],
    // The reader never builds: no cargo check on save (there are no saves), and build scripts and proc macros
    // only as rust-analyzer's defaults run them.
    initialization: || json!({ "checkOnSave": false }),
    config_section: "rust-analyzer",
    experimental: || json!({ "serverStatusNotification": true }),
    reports_status: true,
    limits: "Definitions inside macro expansions or generated code may point at sources rust-analyzer cannot show",
    runs: "rust-analyzer would run this project's build scripts and proc macros through Cargo, which also reads its .cargo/config.toml and rust-toolchain.toml",
    // Build-script and proc-macro data are built into the reader's cache, never the project's `target/`.
    root_env: |root, cache, _, _, _| Ok(rust_env(root, cache)),
    ..DEFAULT
},
Provider {
    id: "pyright",
    name: "Pyright",
    languages: &[Language::Python],
    language_id: |_, _| "python",
    executable: "pyright-langserver",
    args: &["--stdio"],
    // `pyright-langserver` has no version flag and names no version when initialized: its npm package says it.
    // (Never run the `pyright` command for it: the PyPI wrapper of that name downloads Node.js and Pyright.)
    version: Version::Package("pyright"),
    tested: Some("1.1.414"),
    setup: "Install Pyright with npm (`npm install -g pyright`, which needs Node.js) so that `pyright-langserver` is on PATH, or set its `executable` and `env.PATH` in providers.json (the PyPI `pyright` package downloads Node.js and Pyright when it first runs); Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: python_root,
    no_root: "no Python project encloses this file; set a workspace root",
    origins: &[("/typeshed-fallback/", "Pyright's bundled type stubs"), ("/site-packages/", "an installed Python package"), ("/dist-packages/", "an installed Python package"), ("/lib/python3.", "the Python standard library")],
    // The user's settings for Pyright live under `python` (`python.analysis.*`, `python.pythonPath`).
    initialization: || json!({}),
    config_section: "python",
    // The environment configured in pyrightconfig.json, [tool.pyright] or python.pythonPath, which must exist.
    environment: Some(super::python::describe),
    limits: "Types and definitions come from Pyright's static analysis of the project and the Python environment named in Server Details: dynamic attributes, monkey patching and unresolved imports (packages not installed in that environment) are not followed; a configured environment that is missing stops it rather than letting it use another; Lenz reads that environment's Python version from its pyvenv.cfg and runs a project environment's interpreter for it only in a folder you trust (Restricted in the status bar, or Trust Project Tools in This Folder), where Pyright is also given a relative python.pythonPath; it offers no formatting, quick fixes or organize imports (Format Document and Organize Imports run the project's configured ruff or black instead); files under hidden folders are not part of its workspace by default (no workspace symbols there); usages asked at a use leave out that use",
    ..DEFAULT
},
Provider {
    id: "typescript-language-server",
    name: "typescript-language-server",
    // TSX belongs here, never to the HTML server.
    languages: &[Language::TypeScript, Language::Tsx, Language::JavaScript],
    language_id: typescript_language_id,
    executable: "typescript-language-server",
    args: &["--stdio"],
    version: Version::Flag(&["--version"]),
    tested: Some("6.0.1"),
    setup: "Install it with npm (`npm install -g typescript-language-server typescript`, which needs Node.js) so that `typescript-language-server` is on PATH, or set its `executable` and `env.PATH` in providers.json; it uses the project's own `typescript` from node_modules, else set `tsserver.path` in its `settings`, and starts only in a folder you trust (Restricted in the status bar); Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: typescript_root,
    no_root: "no TypeScript or JavaScript project encloses this file; set a workspace root",
    origins: TYPESCRIPT_ORIGINS,
    // `tsserver.path` (a TypeScript with `lib/tsserver.js`) goes in the user's settings when the project has none.
    initialization: || json!({}),
    config_section: "typescript",
    limits: "Navigation follows TypeScript's project model (tsconfig.json/jsconfig.json): files outside every project get a default one; plain JavaScript without types is resolved by inference; it needs a TypeScript with tsserver (TypeScript 6 or older: TypeScript 7 projects are served by typescript-go); it loads the project's own TypeScript (node_modules/typescript/lib/tsserver.js) when there is one, as editors running it do, so it starts only in a folder you trust",
    runs: "typescript-language-server would load this project's own TypeScript from node_modules and the plugins its tsconfig.json names",
    ..DEFAULT
},
// TypeScript 7's own language server (`tsc --lsp`), for workspaces where typescript-language-server finds no
// TypeScript with tsserver: chosen per workspace by [`serving`], never by language alone.
Provider {
    id: "typescript-go",
    name: "typescript-go",
    languages: &[Language::TypeScript, Language::Tsx, Language::JavaScript],
    language_id: typescript_language_id,
    executable: "tsc",
    args: &["--lsp", "--stdio"],
    // It names itself and its version when initialized (`typescript-go 7.0.2`).
    version: Version::Initialize,
    tested: Some("7.0.2"),
    setup: "Install TypeScript 7 globally (`npm install -g typescript@7`, which needs Node.js) so that its `tsc` is on PATH, or set its `executable` and `env.PATH` in providers.json; a project's own `tsc` (TypeScript 7 in its node_modules/.bin) runs only after you open its folder and trust it (Restricted in the status bar, or Trust Project Tools in This Folder); Install Language Server offers explicit managed installation where supported; upgrades are never automatic",
    root: typescript_root,
    no_root: "no TypeScript or JavaScript project encloses this file; set a workspace root",
    config_section: "typescript",
    locate: Some(go_executable),
    // Says when the project's own `tsc` is not run because its folder is not trusted.
    environment: Some(go_tools),
    origins: TYPESCRIPT_ORIGINS,
    limits: "TypeScript 7's native language server, used where the project's TypeScript (else the installed one) is TypeScript 7: navigation follows TypeScript's project model (tsconfig.json/jsconfig.json); the project's own `tsc` (node_modules/.bin) is the project's program and runs only in a folder you trust (Restricted in the status bar, or Trust Project Tools in This Folder), else the one on PATH or named in providers.json does; no type hierarchy from the server (the reader's own, from syntax, is used)",
    ..DEFAULT
},
Provider {
    id: "jdtls",
    name: "Eclipse JDT LS",
    languages: &[Language::Java],
    language_id: |_, _| "java",
    executable: "jdtls",
    args: &[],
    // Eclipse metadata (.project, .classpath, .settings) in its workspace-data folder, never the project: read at
    // startup, so a JVM property (as VS Code's Java extension passes it).
    fixed_args: &[JDT_NO_PROJECT_METADATA],
    blind_to: &[("kt", "Kotlin callers are not included (JDT LS does not index Kotlin)"), ("kts", "Kotlin callers are not included (JDT LS does not index Kotlin)")],
    // Its launcher has no version flag (it would start the server); it names its version when initialized.
    version: Version::Initialize,
    tested: Some("1.61.0"),
    setup: "Install Eclipse JDT LS (a `jdtls` launcher; it needs Python 3 and Java 21 or newer, Java 25 or newer from JDT LS 1.63, from JAVA_HOME or PATH) so that `jdtls` is on PATH, or set its `executable` and `env` (PATH, JAVA_HOME) in providers.json; Install Language Server offers explicit managed installation where supported; upgrades are never automatic",
    root: java_root,
    no_root: "no Java project encloses this file; set a workspace root",
    origins: &[("/.m2/repository/", "a Maven dependency"), ("/.gradle/caches/", "a Gradle dependency")],
    // Class files without a source file open as retrieved source; the user's `settings` go under `settings`. A
    // reader never builds: no build output. JDT LS answers parameter information only when the client turns it on.
    initialization: || json!({
        "extendedClientCapabilities": { "classFileContentsSupport": true },
        // A changed build file re-imports the project without asking (JDT LS would otherwise prompt); the user's
        // `java.configuration.updateBuildConfiguration` wins.
        "settings": { "java": { "autobuild": { "enabled": false }, "configuration": { "updateBuildConfiguration": "automatic" }, "signatureHelp": { "enabled": true, "description": { "enabled": true } } } },
    }),
    config_section: "java",
    build_files: &["pom.xml", "build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts", "gradle.properties"],
    reports_status: true,
    workspace_data: Some("-data"),
    virtual_contents: Some("java/classFileContents"),
    limits: "Maven and Gradle projects are imported by JDT LS itself (it may download build plugins and dependencies and write build output), so it starts only in a folder you trust; folders without a build file are read as a plain source tree; Kotlin files are not part of its index",
    runs: "Eclipse JDT LS would import this project with Maven or Gradle, running its build files, wrapper and build plugins",
    ..DEFAULT
},
Provider {
    id: "vscode-html",
    name: "VS Code HTML",
    languages: &[Language::Html],
    language_id: |_, _| "html",
    // vscode-langservers-extracted's command, else the server VS Code itself ships.
    executable: "vscode-html-language-server",
    args: &["--stdio"],
    version: Version::Package("vscode-langservers-extracted"),
    // VS Code's own version for its built-in server; the npm package's for `vscode-langservers-extracted`.
    tested: Some("1.141.0 or 4.10.0"),
    setup: "Install VS Code (its built-in HTML server is used, with Node.js on PATH) or `npm install -g vscode-langservers-extracted` so that `vscode-html-language-server` is on PATH, or set its `executable` and `args` in providers.json; Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: |file, browse, _| web_root(file, browse),
    no_root: "no folder holds this file; set a workspace root",
    origins: &[("/node_modules/", "an npm dependency")],
    // Its embedded <style> and <script> blocks are served too. It formats only when asked (Format Document, or a
    // project's format on save), as a draft edit; its `format` settings are the user's.
    initialization: || json!({ "provideFormatter": true, "embeddedLanguages": { "css": true, "javascript": true } }),
    config_section: "html",
    sections: &[("css", true), ("javascript", true), ("js/ts", false)],
    // As VS Code does, with `autoClosingTags` (on unless the settings say `false`): `>` closes the element just
    // opened, `</` the innermost one left open.
    auto_insert: Some(AutoInsert { method: "html/autoInsert", kind: "autoClose", triggers: &['>', '/'], setting: "autoClosingTags" }),
    bundled: Some("html-language-features/server/dist/node/htmlServerMain.js"),
    limits: "Tags, attributes and closing tags are completed and closed from HTML's own vocabulary; CSS in <style> and style attributes and JavaScript in <script> and event attributes are served (no TypeScript, JSX or template languages; no quick fixes or organize imports); definitions and usages stay within the page's own blocks: classes, ids, links and templates are not followed to other files or frameworks, and there are no workspace symbols (find text or declarations instead); usages include the declaration",
    ..DEFAULT
},
Provider {
    id: "vscode-css",
    name: "VS Code CSS",
    languages: &[Language::Css],
    language_id: |_, _| "css",
    executable: "vscode-css-language-server",
    args: &["--stdio"],
    version: Version::Package("vscode-langservers-extracted"),
    tested: Some("1.141.0 or 4.10.0"),
    setup: "Install VS Code (its built-in CSS server is used, with Node.js on PATH) or `npm install -g vscode-langservers-extracted` so that `vscode-css-language-server` is on PATH, or set its `executable` and `args` in providers.json; Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: |file, browse, _| web_root(file, browse),
    no_root: "no folder holds this file; set a workspace root",
    origins: &[("/node_modules/", "an npm dependency")],
    initialization: || json!({ "provideFormatter": false }),
    config_section: "css",
    bundled: Some("css-language-features/server/dist/node/cssServerMain.js"),
    limits: "Custom properties, @keyframes and other names within the same stylesheet only: selectors are not linked to HTML, templates or other stylesheets, and there are no workspace symbols (find text or declarations instead); usages include the declaration",
    ..DEFAULT
},
Provider {
    id: "ruby-lsp",
    // Its Enter edits close the block just opened with `end` (only while the file does not parse), continue a `#`
    // comment and close a heredoc.
    formats_on_enter: true,
    // It answers this from its worker, in order behind text changes, without reading any document.
    sync_barrier: Some("rubyLsp/workspace/addons"),
    dependencies: Some("rubyLsp/workspace/dependencies"),
    name: "Ruby LSP",
    languages: &[Language::Ruby],
    language_id: |_, _| "ruby",
    executable: "ruby-lsp",
    args: &[],
    // `--version` prints it and exits before any bundle is composed.
    version: Version::Flag(&["--version"]),
    tested: Some("0.26.11"),
    setup: "Install it with `gem install ruby-lsp` (for your user: `--user-install`, with that gem bin folder on PATH) so that `ruby-lsp` is on PATH, or set its `executable` and `env` (PATH, GEM_HOME, a version manager's shims) in providers.json; Install Language Server offers explicit managed installation where supported; upgrades are never automatic",
    root: ruby_root,
    no_root: "no Gemfile encloses this file; set a workspace root",
    // Installed gems by their installation folders (user, system, version managers, vendored bundles), never a
    // project's own `gems/` folder; most specific first (RBS ships as a gem).
    origins: &[("/gems/rbs-", "RBS core signatures"), ("/gem/ruby/", "an installed gem"), ("/ruby/gems/", "an installed gem"), ("/bundle/ruby/", "an installed gem"), ("/lib/ruby/3.", "the Ruby standard library")],
    // Formatter and linters as Ruby LSP detects them in the project's bundle (RuboCop when it is a dependency, which
    // loads the project's own configuration): Format Document and problems use the project's configured tools.
    initialization: || json!({ "formatter": "auto", "indexing": { "excludedGems": RUBY_TOOLING_GEMS } }),
    config_section: "rubyLsp",
    root_env: ruby_env,
    // It updates its index of closed files only from the client's reports.
    watched_files: true,
    navigates: &["rbs"],
    // Its index answers in characters even with UTF-8 negotiated (0.26.11: `Círculo` in a file not open ends a
    // byte short); characters are UTF-16 units outside the astral planes. With UTF-16 its parameter information
    // finds nothing on a line holding an astral character (0.26.11), a smaller loss than misplaced definitions.
    utf8: false,
    limits: "Definitions and usages come from Ruby LSP's static index of the project and its installed gems: dynamically defined methods, `method_missing` and metaprogramming are not followed; method usages are matched by name (any receiver); usages include the declaration; workspace symbols match qualified names (`Shapes::Círculo`: a short name in a long namespace may not be found); it runs in the project's bundle (with `ruby-lsp` added in the reader's cache when the project does not lock it), so every locked gem must be installed (`bundle install`; the reader never installs one) or it does not start; Bundler evaluates the Gemfile and Ruby LSP loads the add-ons of gems in that bundle and in the project (`**/ruby_lsp/**/addon.rb`), as editors running it do, so it starts only in a folder you trust",
    runs: "Ruby LSP would run Bundler on this project's Gemfile and load the add-ons of its bundle and of the project (a Rails app boots)",
    ..DEFAULT
},
Provider {
    id: "kotlin-lsp",
    name: "Kotlin LSP",
    languages: &[Language::Kotlin],
    language_id: |_, _| "kotlin",
    // JetBrains' standalone server (`bin/intellij-server` in its archive; `kotlin-lsp` is its documented command).
    executable: "kotlin-lsp",
    args: &[],
    // Its transport, and no usage data sent (its default too).
    fixed_args: &["--stdio", "--data-sharing=none"],
    version: Version::Flag(&["--version"]),
    tested: Some("263.6379.0"),
    setup: "Install JetBrains' standalone Kotlin LSP (https://github.com/Kotlin/kotlin-lsp/releases; it bundles its own Java runtime) and put its `bin/intellij-server` on PATH as `kotlin-lsp`, or set its `executable` in providers.json; the reader never installs or upgrades it",
    // Its Maven/Gradle import covers the outermost build, as JDT LS's does.
    root: java_root,
    no_root: "no Maven or Gradle project encloses this file; set a workspace root",
    origins: &[("/.m2/repository/", "a Maven dependency"), ("/.gradle/caches/", "a Gradle dependency")],
    config_section: "kotlin",
    // Its caches and indexes, per project and launch, in the reader's cache (never the user's IDE caches).
    workspace_data: Some("--system-path"),
    limits: "Kotlin files of Maven and Gradle (JVM) projects, which it imports by running the build tool (it may download plugins and dependencies); a folder without a build is not imported (definitions within a file only); Java sources of the project are part of its index (Kotlin to Java works), but Java files belong to JDT LS, which does not index Kotlin (Java to Kotlin is not followed), and the two are never combined into one answer; library sources inside jars (the Kotlin standard library) are not retrieved; an EAP build of a partly closed-source server; it starts only in a folder you trust",
    runs: "Kotlin LSP would import this project with Gradle or Maven, running its build files and build plugins",
    ..DEFAULT
},
Provider {
    id: "gopls",
    name: "gopls",
    languages: &[Language::Go],
    language_id: |_, _| "go",
    executable: "gopls",
    args: &[],
    // `golang.org/x/tools/gopls v0.24.0` and its build line.
    version: Version::Flag(&["version"]),
    tested: Some("v0.24.0"),
    setup: "Install it with `go install golang.org/x/tools/gopls@latest` (it needs the Go toolchain) and put its folder (usually ~/go/bin) on PATH, or set its `executable` in providers.json; Install Language Server offers explicit managed installation where supported; upgrades are never automatic",
    root: |file, browse, bound| go_root(file, bound.or(browse)),
    no_root: "no go.mod or go.work encloses this file; set a workspace root",
    origins: &[("/pkg/mod/", "a Go module dependency"), ("/go/src/", "the Go standard library")],
    initialization: || json!({}),
    config_section: "gopls",
    limits: "Module-aware through the Go toolchain on PATH (`go env`); it may download missing modules through GOPROXY when it loads the workspace, so it starts only in a folder you trust; files outside the module or excluded by build tags are not analyzed",
    runs: "gopls would run the go command on this project, which follows its go.mod and go.work (a toolchain they name) and builds cgo code",
    ..DEFAULT
},
Provider {
    id: "blood",
    name: "Blood",
    languages: &[Language::Blood],
    language_id: |_, _| "blood",
    executable: "blood",
    args: &["lsp"],
    version: Version::Flag(&["--version"]),
    tested: Some("0.0.25"),
    setup: "Install Blood (https://github.com/anomalyco/blood; its language server is `blood lsp`) so that `blood` is on PATH, or set its `executable` in providers.json; the reader never installs it",
    root: |file, browse, bound| blood_root(file, bound.or(browse)).or_else(|| web_root(file, browse)),
    no_root: "no folder holds this file; set a workspace root",
    initialization: || json!({}),
    config_section: "blood",
    locate: Some(blood_executable),
    limits: "Problems, hover, definitions and symbols of the project's packages: Blood's server has no usages, suggestions, rename or formatting yet",
    runs: "Blood's language server would start the version of Blood that this project's package.blood or workspace.blood names",
    ..DEFAULT
},
Provider {
    id: "yaml-language-server",
    name: "yaml-language-server",
    languages: &[Language::Yaml],
    language_id: |_, _| "yaml",
    executable: "yaml-language-server",
    args: &["--stdio"],
    // It names itself with an `unknown` version unless its launcher sets one: its npm package says it.
    version: Version::Package("yaml-language-server"),
    tested: Some("2.0.0"),
    setup: "Install it with npm (`npm install -g yaml-language-server`, which needs Node.js 22.13 or newer) so that `yaml-language-server` is on PATH, or set its `executable` and `env.PATH` in providers.json; Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: |file, browse, _| web_root(file, browse),
    no_root: "no folder holds this file; set a workspace root",
    // Schemas only from the user's settings and the files themselves: the SchemaStore catalog and the Kubernetes CRD
    // store are off unless the settings turn them on. Formatting stays on (yaml-language-server 2.0.0 stops formatting
    // when `format` settings leave `enable` out).
    initialization: || json!({ "schemaStore": { "enable": false }, "kubernetesCRDStore": { "enable": false }, "format": { "enable": true } }),
    config_section: "yaml",
    sections: &[("http", false)],
    environment: Some(yaml_schemas),
    registrations: |settings| if yaml_downloads(settings) { Vec::new() } else { vec![("yaml/registerContentRequest", Value::Null)] },
    // Its indentation for suggestions and quick fixes (without it, 2.0.0 converts a tab to the text `undefined`); it
    // takes the `[yaml]` size only when the `editor` section turns indentation detection off.
    computed: |section, root| match section {
        "[yaml]" => {
            let file = root.unwrap_or(Path::new("")).join("lenz.yaml");
            Some(json!({ "editor.tabSize": crate::preferences::resolve(&file, None, Some(Language::Yaml)).size.0 }))
        }
        "editor" => Some(json!({ "detectIndentation": false })),
        _ => None,
    },
    answer: yaml_anchored_globs,
    limits: "Keys, values, descriptions and validation come from JSON schemas mapped to the file: `schemas` in its provider settings (globally or per project, paths relative to the workspace root), or a `$schema` key or `# yaml-language-server: $schema=` modeline in the file (relative to the file); remote schemas (http and https, the `kubernetes` keyword) and the SchemaStore catalog are not downloaded unless its settings set `remoteSchemas` (or `schemaStore.enable`) to true; without a schema only YAML syntax is checked; its schema commands (Jump to Schema) are not run",
    ..DEFAULT
},
Provider {
    id: "bash-language-server",
    name: "bash-language-server",
    // `.zsh` files and zsh startup files too: the server parses them with its Bash grammar; ShellCheck and shfmt skip zsh.
    languages: &[Language::Bash],
    language_id: |_, _| "shellscript",
    executable: "bash-language-server",
    args: &["start"],
    // Its npm package says it (read, never run).
    version: Version::Package("bash-language-server"),
    tested: Some("5.8.1"),
    setup: "Install it with npm (`npm install -g bash-language-server`, which needs Node.js) so that `bash-language-server` is on PATH, or set its `executable` and `env.PATH` in providers.json; problems and formatting do not need it (Lenz runs ShellCheck and shfmt itself, below); Install Language Server offers an explicit managed install; it never upgrades automatically",
    root: |file, browse, _| web_root(file, browse),
    no_root: "no folder holds this file; set a workspace root",
    // Lenz runs ShellCheck and shfmt itself, as the shell it identifies (see `shell`): the server is sent empty paths
    // for both, and its quick fixes and formatting are not asked. Its explainshell lookups stay off (they send words
    // of the script to a web service) unless the settings name an endpoint.
    initialization: || json!({ "explainshellEndpoint": "" }),
    config_section: "bashIde",
    withheld: super::shell::withheld,
    ignores: &["codeActionProvider", "documentFormattingProvider"],
    limits: "Variables, functions and their definitions and usages come from bash-language-server's own parse of the script and the files it sources (`source`/`.` with a literal path, or a ShellCheck `source=` directive), plus up to 500 shell files of the workspace it analyses in the background; the script is never run or sourced (the server completes a command's options through Bash's installed completion scripts and documents builtins and installed commands with `help` and `man`); zsh files are parsed as Bash by the server for navigation but receive no syntax validation or formatting; built-in Bash-compatible parsing reports structural syntax errors independently of ShellCheck; additional diagnostics come from ShellCheck and formatting from shfmt, which Lenz runs itself as the shell it identifies",
    ..DEFAULT
},
Provider {
    id: "dbt",
    name: "dbt",
    // Only a project of dbt 2 has it: other SQL, and dbt 1, have no server, and nothing is said of one.
    languages: &[Language::Sql],
    language_id: |_, _| "jinja-sql",
    executable: "dbt",
    args: &["lsp"],
    setup: "Install dbt 2 in the project's Python environment (python -m pip install \"dbt>=2\"), or set its `executable` in providers.json; dbt 1 has no language server, and Lenz answers about names, columns and lineage itself with both",
    root: |file, _, bound| crate::run_config::dbt::root_of(file, bound),
    no_root: "",
    locate: Some(dbt_executable),
    config_section: "dbt",
    root_env: |_, _, _, _, _| Ok(vec![("DBT_SEND_ANONYMOUS_USAGE_STATS".into(), "false".into()), ("DO_NOT_TRACK".into(), "1".into())]),
    ignores: &["definitionProvider", "referencesProvider", "hoverProvider", "completionProvider", "renameProvider", "codeActionProvider", "documentFormattingProvider", "documentRangeFormattingProvider", "signatureHelpProvider", "inlayHintProvider", "semanticTokensProvider", "codeLensProvider", "documentHighlightProvider", "documentSymbolProvider"],
    watched_files: true,
    limits: "Problems only: Lenz itself answers about names, columns, usages, renames and lineage, with every version of dbt. dbt finds wrong columns and types only where the project sets `static_analysis: strict`, for a model and everything above it; without that it reports SQL that it cannot read. It writes its results to the project's `target` and `logs` folders",
    runs: "dbt's language server would compile this project, running its macros",
    ..DEFAULT
},
];

/// yaml-language-server's `schemas` with each relative glob anchored at workspace root (`config/*.yaml` becomes
/// `<root>/**/config/*.yaml`, a leading `!` kept). It matches `**/` + the glob against the whole path without dot
/// folders (2.0.0), so a project under a hidden folder (`~/.config/app`) matched nothing; the root spelled out does.
fn yaml_anchored_globs(mut settings: Value, root: Option<&Path>) -> Value {
    let Some(root) = root.and_then(Path::to_str) else { return settings };
    let escaped: String = root.trim_end_matches('/').chars().flat_map(|c| {
        let special = matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '(' | ')' | '!' | '+' | '@' | '\\');
        special.then_some('\\').into_iter().chain(std::iter::once(c))
    }).collect();
    let anchor = |glob: &mut Value| {
        let Some(text) = glob.as_str() else { return };
        let (bang, body) = text.strip_prefix('!').map_or(("", text), |b| ("!", b));
        if body.is_empty() || body.starts_with('/') { return; }
        *glob = Value::String(format!("{bang}{escaped}/**/{}", body.trim_start_matches("./")));
    };
    for globs in settings.get_mut("schemas").and_then(Value::as_object_mut).into_iter().flat_map(|m| m.values_mut()) {
        match globs {
            Value::Array(list) => list.iter_mut().for_each(anchor),
            glob => anchor(glob),
        }
    }
    settings
}

/// Whether yaml-language-server's settings let it download schemas: `remoteSchemas` (Lenz's own switch) or SchemaStore,
/// whose catalog and schemas are remote.
fn yaml_downloads(settings: &Value) -> bool {
    settings["remoteSchemas"] == true || settings["schemaStore"]["enable"] == true
}

/// Where yaml-language-server's schemas come from, for Server Details: settings only, never a file's contents.
fn yaml_schemas(_: &Path, settings: &Value, _: Option<&std::ffi::OsStr>, _: Option<&Path>) -> Result<String, String> {
    let mappings = settings["schemas"].as_object().map_or(0, serde_json::Map::len);
    let mapped = match mappings {
        1 => "1 schema mapping in providers.json".to_owned(),
        n => format!("{n} schema mappings in providers.json"),
    };
    Ok(if yaml_downloads(settings) {
        let store = if settings["schemaStore"]["enable"] == true { " and the SchemaStore catalog" } else { "" };
        format!("Schemas: {mapped}, `$schema` keys and modelines in files; the server downloads remote schemas{store}, as its provider settings allow")
    } else {
        format!("Schemas: local files only ({mapped}, `$schema` keys and modelines in files); remote schemas and the SchemaStore catalog are not downloaded (set `remoteSchemas` to true in its provider settings to allow it)")
    })
}

/// A provider's launch variables for a workspace root: see [`Provider::root_env`]. Its last argument is the folder no
/// lookup goes above (the opened folder holding the root, else the root).
pub type RootEnv = fn(&Path, &Path, &Path, &[(String, String)], &Path) -> Result<Vec<(String, String)>, String>;

/// Ruby LSP runs in a bundle Bundler sets up (`-rbundler/setup`, as editors' `bundle exec` does): outside one it
/// loads the add-ons of every installed version of every gem, and a version conflict among them ends its
/// `initialized` before indexing starts (0.26.11: `Gem::ConflictError`, indexing at 0% for good). The bundle is the
/// project's own when it already locks `ruby-lsp`, else the project's plus `ruby-lsp`, composed in the reader's cache
/// from installed gems only (`bundle lock --local`) and kept while its inputs stay the same. Nothing is written to the
/// project and nothing is downloaded; the project's `.bundle/config` still applies.
fn ruby_env(root: &Path, cache: &Path, exe: &Path, env: &[(String, String)], within: &Path) -> Result<Vec<(String, String)>, String> {
    // At or above the root, never above the opened folder: a root set inside a project keeps its bundle.
    let gemfile = root.ancestors().take_while(|d| d.starts_with(within)).find_map(gemfile_in);
    let project = gemfile.as_deref().and_then(Path::parent).unwrap_or(root);
    let lock = gemfile.as_ref().map(|g| g.with_file_name(if g.ends_with("gems.rb") { "gems.locked" } else { "Gemfile.lock" }));
    let lock = lock.and_then(|l| std::fs::read_to_string(l).ok());
    let rubyopt = std::iter::once("-rbundler/setup".to_owned()).chain(std::env::var("RUBYOPT").ok().filter(|o| !o.is_empty())).collect::<Vec<_>>().join(" ");
    let mut vars = vec![("RUBYOPT".to_owned(), rubyopt)];
    let config = project.join(".bundle");
    if config.is_dir() {
        vars.push(("BUNDLE_APP_CONFIG".into(), config.display().to_string()));
        // A relative install path is the project's, not the composed bundle's.
        let path = std::fs::read_to_string(config.join("config")).ok().and_then(|c| c.lines().find_map(|l| l.strip_prefix("BUNDLE_PATH:").map(|v| v.trim().trim_matches(['"', '\'']).to_owned())));
        if let Some(path) = path.filter(|p| !p.is_empty() && Path::new(p).is_relative()) {
            vars.push(("BUNDLE_PATH".into(), project.join(path).display().to_string()));
        }
    }
    if let (Some(gemfile), Some(lock)) = (&gemfile, &lock) && locks(lock, "ruby-lsp") {
        vars.push(("BUNDLE_GEMFILE".into(), gemfile.display().to_string()));
        return Ok(vars);
    }
    let dir = cache.join("bundles").join(format!("{}-{:016x}", project.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), fnv(&project.to_string_lossy())));
    let composed = dir.join("Gemfile");
    let text = match &gemfile {
        Some(g) => format!("# The project's bundle with Ruby LSP, composed by Lenz Code.\neval_gemfile({:?})\ngem \"ruby-lsp\", require: false\n", g.display().to_string()),
        None => "# Ruby LSP alone, composed by Lenz Code.\nsource \"https://rubygems.org\"\ngem \"ruby-lsp\", require: false\n".into(),
    };
    // A Rails app also gets the Rails add-on, as Ruby LSP composes it, when it is installed.
    const RAILS: &str = "gem \"ruby-lsp-rails\", require: false\n";
    let rails = lock.as_deref().is_some_and(|l| l.contains("\n    railties (") && !locks(l, "ruby-lsp-rails"));
    let text = if rails { format!("{text}{RAILS}") } else { text };
    vars.push(("BUNDLE_GEMFILE".into(), composed.display().to_string()));
    // What the lock depends on: the bundle, its lock and which installed gems are visible.
    let visible = ["PATH", "GEM_HOME", "GEM_PATH"].map(|k| env.iter().find(|(e, _)| e == k).map(|(_, v)| v.clone()).or_else(|| std::env::var(k).ok()).unwrap_or_default());
    let inputs = format!("{text}\0{}\0{}", lock.as_deref().unwrap_or_default(), visible.join("\0"));
    let stamp = dir.join("inputs");
    if std::fs::read_to_string(&stamp).is_ok_and(|s| s == inputs) && dir.join("Gemfile.lock").is_file() {
        return Ok(vars);
    }
    let failed = |e: String| format!("Cannot compose Ruby LSP's bundle in {}: {e}", dir.display());
    let _ = std::fs::remove_file(&stamp);
    std::fs::create_dir_all(&dir).map_err(|e| failed(e.to_string()))?;
    let copy = lock.as_deref().map_or_else(String::new, |l| absolute_path_sources(l, project));
    let lock_env: Vec<_> = vars.iter().filter(|(k, _)| k != "RUBYOPT").cloned().chain(env.iter().cloned()).collect();
    // The Ruby's own `bundle`, beside `ruby-lsp` (a version manager's bin or shims folder), else the one on PATH.
    let bundle = exe.parent().map(|d| d.join("bundle")).filter(|b| b.is_file()).unwrap_or_else(|| PathBuf::from("bundle"));
    let compose = |text: &str| {
        std::fs::write(&composed, text).and_then(|_| std::fs::write(dir.join("Gemfile.lock"), &copy)).map_err(|e| failed(e.to_string()))?;
        super::runtime::run_args_in(&bundle, &["lock", "--local"], &lock_env, Some(project), std::time::Duration::from_secs(120))
            .map_err(|e| failed(format!("`bundle lock --local` (installed gems only; install missing ones with `bundle install` in the project): {e}")))
    };
    if let Err(e) = compose(&text) {
        if !rails {
            return Err(e);
        }
        compose(&text.replace(RAILS, ""))?;
    }
    std::fs::write(&stamp, inputs).map_err(|e| failed(e.to_string()))?;
    Ok(vars)
}

/// Whether Gemfile.lock text lists `name` among its bundle's own dependencies.
pub(crate) fn locks(lock: &str, name: &str) -> bool {
    lock.lines().skip_while(|l| *l != "DEPENDENCIES").skip(1).take_while(|l| l.starts_with("  "))
        .any(|l| l.trim_start().split([' ', '!']).next() == Some(name))
}

/// Gemfile.lock text with its relative path sources made absolute from `project`, so a copy elsewhere still names them.
fn absolute_path_sources(lock: &str, project: &Path) -> String {
    let mut section = "";
    lock.lines().map(|l| {
        if !l.starts_with(' ') { section = l; }
        match l.strip_prefix("  remote: ") {
            Some(remote) if section == "PATH" && Path::new(remote).is_relative() => format!("  remote: {}\n", project.join(remote).display()),
            _ => format!("{l}\n"),
        }
    }).collect()
}

/// rust-analyzer's builds (build scripts, proc macros) go to a target folder of the root's own in the reader's
/// cache, not the project.
/// A target folder the user's own environment already names is kept.
fn rust_env(root: &Path, cache: &Path) -> Vec<(String, String)> {
    if std::env::var_os("CARGO_TARGET_DIR").is_some() {
        return Vec::new();
    }
    let name = root.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    vec![("CARGO_TARGET_DIR".into(), cache.join(format!("{name}-{:016x}", fnv(&root.to_string_lossy()))).join("target").display().to_string())]
}

/// FNV-1a of `text`: stable folder names.
/// [`fnv`] of a path, as named for its folders in the cache and Lenz's Maven settings.
pub(crate) fn fnv_path(path: &Path) -> u64 { fnv(&path.display().to_string()) }

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A bundle's Gemfile in `dir` (`Gemfile`, else `gems.rb`).
/// The names Bundler reads a project's gems from.
pub(crate) const GEMFILES: [&str; 2] = ["Gemfile", "gems.rb"];

pub(crate) fn gemfile_in(dir: &Path) -> Option<PathBuf> {
    GEMFILES.iter().map(|g| dir.join(g)).find(|g| g.is_file())
}

/// Ruby LSP's workspace: the nearest folder with a `Gemfile` (or `gems.rb`) under the browsing root (each bundle
/// is its own project), else that browsing root; without one, the file's folder.
pub(crate) fn ruby_root(file: &Path, browse: Option<&Path>, bound: Option<&Path>) -> Option<PathBuf> {
    let browse = browse.filter(|b| file.starts_with(b));
    let found = folders(file, bound.or(browse)).find(|d| gemfile_in(d).is_some());
    found.or(browse).or(file.parent()).map(Path::to_owned)
}

/// Where VS Code installations keep their built-in extensions.
pub const VSCODE_EXTENSIONS: [&str; 5] = [
    "/usr/share/code/resources/app/extensions",
    "/opt/visual-studio-code/resources/app/extensions",
    "/usr/lib/code/extensions",
    "/snap/code/current/usr/share/code/resources/app/extensions",
    "/Applications/Visual Studio Code.app/Contents/Resources/app/extensions",
];

/// The first of `roots` holding the server script `relative`, with the VS Code version that ships it (from the
/// `package.json` above its extensions folder; empty when unknown). Read, never run.
pub fn bundled_server(roots: &[&str], relative: &str) -> Option<(PathBuf, String)> {
    roots.iter().map(|r| Path::new(r).join(relative)).find(|p| p.is_file()).map(|script| {
        // VS Code's own package.json is six folders up (`app/extensions/<extension>/server/dist/node/<script>`).
        let version = script.ancestors().skip(1).take(6).filter_map(|d| {
            let json: Value = serde_json::from_slice(&lenz_content::theme::read_bounded(&d.join("package.json")).ok()?).ok()?;
            (json["name"] == "Code" || json["name"] == "code-oss-dev").then(|| json["version"].as_str().map(|v| format!("VS Code {v}"))).flatten()
        }).next();
        (script, version.unwrap_or_default())
    })
}

/// HTML and CSS have no project model: the browsing root the file is in, else its folder.
pub(crate) fn web_root(file: &Path, browse: Option<&Path>) -> Option<PathBuf> {
    browse.filter(|b| file.starts_with(b)).map(Path::to_owned).or_else(|| file.parent().map(Path::to_owned))
}

/// How a provider's version is found before it starts.
#[derive(Clone, Copy, Debug)]
pub enum Version {
    /// The executable itself, with these arguments, prints it and exits.
    Flag(&'static [&'static str]),
    /// The `version` of the npm package of this name that holds the executable (its symlinks resolved): read,
    /// never run.
    Package(&'static str),
    /// Only its `initialize` answer can say (starting it is the check).
    Initialize,
}

impl Provider {
    /// Whether `file` comes from where this provider's dependencies live (its origins: a Cargo registry or git
    /// checkout, the standard library, installed packages).
    pub fn is_dependency(&self, file: &Path) -> bool {
        let text = file.to_string_lossy();
        self.origins.iter().any(|(fragment, _)| text.contains(fragment))
    }
}

pub fn for_language(language: Language) -> Option<(usize, &'static Provider)> {
    PROVIDERS.iter().enumerate().find(|(_, p)| p.languages.contains(&language))
}

/// The folder no project lookup for `file` goes above: the browsing root holding it, else (no folder open, or a file
/// outside it) the trusted folder holding it, as `file`'s own path names it; `None`: only `file`'s own folder.
/// Resolves links: call off the UI thread.
pub fn lookup_bound(file: &Path, browse: Option<&Path>, settings: &Settings) -> Option<PathBuf> {
    if let Some(b) = browse.filter(|b| file.starts_with(b)) {
        return Some(b.to_owned());
    }
    let dir = file.parent()?;
    let real = std::fs::canonicalize(dir).ok()?;
    let trusted = settings.trusted_folder(&real)?;
    dir.ancestors().find(|a| std::fs::canonicalize(a).is_ok_and(|r| r == trusted)).map(Path::to_owned)
}

/// The folder the project's own programs for `dir` (a workspace root, a file's folder) are found no higher than: the
/// highest of `dir` and the folders holding it, no higher than `bound` (the lookup bound), whose links resolve inside
/// the trusted folder deciding that `dir` is trusted. `None` when the user does not trust `dir` or it is not inside
/// `bound`: an opened folder that is not trusted never bounds them because a folder inside it is. Resolves links:
/// call off the UI thread.
pub fn trusted_bound(dir: &Path, bound: &Path, settings: &Settings) -> Option<PathBuf> {
    let real = std::fs::canonicalize(dir).ok()?;
    let trusted = settings.trusted_folder(&real)?;
    // Without links on the way, every folder holding it is its own resolved path.
    if real == dir {
        return Some(if trusted.starts_with(bound) { trusted } else { bound }).filter(|b| dir.starts_with(b)).map(Path::to_owned);
    }
    dir.ancestors().take_while(|a| a.starts_with(bound) && std::fs::canonicalize(a).is_ok_and(|r| r.starts_with(trusted))).last().map(Path::to_owned)
}

/// `file`'s folders, nearest first, up to the browsing root holding it, else only its own folder: no project lookup
/// goes above the opened folder (a manifest above it belongs to someone else's project).
pub(crate) fn folders<'a>(file: &'a Path, browse: Option<&'a Path>) -> impl Iterator<Item = &'a Path> + Clone {
    let bound = browse.filter(|b| file.starts_with(b)).or(file.parent());
    file.ancestors().skip(1).take_while(move |d| bound.is_some_and(|b| d.starts_with(b)))
}

/// Pyright's project: the nearest directory with a `pyrightconfig.json`, else with a `pyproject.toml`,
/// `setup.py` or `setup.cfg`, never above the browsing root the file is in; else that browsing root; else the
/// file's directory. (A `pyrightconfig.json` higher up wins over a nearer project file, as Pyright's own
/// configuration discovery does.)
pub(crate) fn python_root(file: &Path, browse: Option<&Path>, bound: Option<&Path>) -> Option<PathBuf> {
    let browse = browse.filter(|b| file.starts_with(b));
    let dirs = || folders(file, bound.or(browse));
    dirs()
        .find(|d| d.join("pyrightconfig.json").is_file())
        .or_else(|| dirs().find(|d| ["pyproject.toml", "setup.py", "setup.cfg"].iter().any(|m| d.join(m).is_file())))
        .map(Path::to_owned)
        .or_else(|| browse.map(Path::to_owned))
        .or_else(|| file.parent().map(Path::to_owned))
}

/// Where TypeScript's dependencies come from, for both TypeScript servers (origins are looked up by language);
/// TypeScript 7 keeps its library declarations in its platform package (`@typescript/typescript-linux-x64/lib/`).
const TYPESCRIPT_ORIGINS: &[(&str, &str)] = &[("/node_modules/typescript/lib/", "TypeScript's library declarations"), ("/node_modules/@typescript/typescript-", "TypeScript's library declarations"), ("/node_modules/@types/", "a type declaration package"), ("/node_modules/", "an npm dependency")];

/// The protocol `languageId` of a TypeScript, TSX or JavaScript file.
fn typescript_language_id(language: Language, path: &Path) -> &'static str {
    match (language, path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("jsx"))) {
        (Language::Tsx, _) => "typescriptreact",
        (Language::TypeScript, _) => "typescript",
        (_, true) => "javascriptreact",
        _ => "javascript",
    }
}

/// Whether provider `p` has a server for workspace `root` at all: dbt before version 2 has none, which is no problem to
/// tell the user about. Reads files: call off the UI thread.
pub fn exists(p: usize, root: &Path, settings: &Settings, within: Option<&Path>) -> bool {
    PROVIDERS[p].id != "dbt" || dbt_executable(root, &settings.launch_in(&PROVIDERS[p], root, Some(within.unwrap_or(root)))).is_ok()
}

/// The dbt 2 for the project in `root`: the one its settings name, else of the project's Python environment (never above
/// the trusted folder), else on PATH.
fn dbt_executable(root: &Path, launch: &Launch) -> Result<PathBuf, String> {
    if launch.executable != Path::new("dbt") {
        return find_executable(&launch.executable, launch.path()).ok_or_else(|| format!("`{}` was not found", launch.executable.display()));
    }
    crate::run_config::dbt::second(root, launch.trusted.as_deref(), launch.path()).ok_or_else(|| "there is no dbt 2 in the project's Python environment or on PATH".into())
}

/// The provider serving workspace `root` for provider `p`'s languages (`p` is [`for_language`]'s) in browsing root
/// `browse`: `p` itself, except that typescript-go serves TypeScript where typescript-language-server would find no
/// TypeScript with tsserver and a TypeScript 7 `tsc` can run (or the project has one that runs once its folder is
/// trusted). `trusted`: where the project's own programs may be found ([`trusted_bound`]; `None`: the user does not
/// trust `root`). Reads files and looks on PATH: call off the UI thread.
pub fn serving(p: usize, root: &Path, settings: &Settings, browse: Option<&Path>, trusted: Option<&Path>) -> usize {
    let go = || PROVIDERS.iter().position(|q| q.id == "typescript-go");
    match PROVIDERS[p].id {
        "typescript-language-server" if typescript_go_serves(&PROVIDERS[p], root, settings, browse, trusted) => go().unwrap_or(p),
        _ => p,
    }
}

/// The provider whose settings hold `q`'s per-folder choices (disabled, workspace roots): the first for its
/// languages, so both TypeScript servers share them.
pub fn primary(q: usize) -> usize {
    PROVIDERS[q].languages.first().and_then(|l| for_language(*l)).map_or(q, |(p, _)| p)
}

/// typescript-language-server uses the tsserver its settings name, else the workspace's TypeScript, else the one
/// installed beside it; TypeScript 7 has no tsserver. typescript-go serves when none of those has one and it can run,
/// or the project has its own TypeScript 7 `tsc` that is not trusted (its status then says how to trust it).
fn typescript_go_serves(tls: &Provider, root: &Path, settings: &Settings, browse: Option<&Path>, trusted: Option<&Path>) -> bool {
    let Some(go) = PROVIDERS.iter().find(|q| q.id == "typescript-go") else { return false };
    let launch = settings.launch_in(go, root, trusted);
    // Never above the browsing root holding the workspace (without one, the workspace root).
    let within = browse.filter(|b| root.starts_with(b)).unwrap_or(root);
    if go_executable(root, &launch).is_err() && (launch.executable != Path::new("tsc") || project_tsc(root, within).is_none()) {
        return false;
    }
    // A named tsserver it ignores when the file is not there, as it does.
    let named = settings.initialization(tls, Some(root)).get("tsserver").is_some_and(|t| ["path", "fallbackPath"].iter().any(|k| t.get(k).and_then(Value::as_str).is_some_and(|p| Path::new(p).is_file())));
    if named {
        return false;
    }
    if let Some(ts) = root.ancestors().take_while(|d| d.starts_with(within)).map(|d| d.join("node_modules/typescript")).find(|t| t.join("package.json").is_file()) {
        return !ts.join("lib/tsserver.js").is_file();
    }
    let launch = settings.launch(tls);
    let own = find_executable(&launch.executable, launch.path()).and_then(|e| std::fs::canonicalize(e).ok());
    !own.is_some_and(|e| e.ancestors().any(|d| d.join("node_modules/typescript/lib/tsserver.js").is_file()))
}

/// Blood's program, looked up as for running: on the launch's `PATH`, else where its installer puts it.
fn blood_executable(_: &Path, launch: &Launch) -> Result<PathBuf, String> { crate::run_config::blood::blood(&launch.env) }

/// typescript-go's executable for workspace `root`: the one its settings name, else a TypeScript 7 `tsc` (older
/// ones have no `--lsp`): the project's own (`node_modules/.bin`, at the root or above but never above the trusted
/// folder) when the launch trusts the opened folder, else on PATH. `Err`: why none can run.
pub fn go_executable(root: &Path, launch: &Launch) -> Result<PathBuf, String> {
    if launch.executable != Path::new("tsc") {
        return find_executable(&launch.executable, launch.path()).ok_or_else(|| format!("`{}` was not found", launch.executable.display()));
    }
    if let Some(tsc) = launch.trusted.as_deref().and_then(|t| project_tsc(root, t)) {
        return Ok(tsc);
    }
    if let Some(tsc) = find_executable(Path::new("tsc"), launch.path()).filter(|e| major_seven(package_version(e, "typescript"))) {
        return Ok(tsc);
    }
    Err(match project_tsc(root, root) {
        Some(tsc) => format!("the project's own `tsc` ({}) is the project's program and runs only in a folder you trust: open the folder and trust it (Restricted in the status bar, or Trust Project Tools in This Folder), or put a TypeScript 7 `tsc` on PATH", tsc.display()),
        None if launch.trusted.is_some() => "no TypeScript 7 `tsc` it can run was found in the project's node_modules/.bin or on PATH".into(),
        None => "no TypeScript 7 `tsc` it can run was found on PATH (a project's own node_modules/.bin/tsc runs only in a folder you trust)".into(),
    })
}

/// Whether a `version` is TypeScript 7 or newer.
fn major_seven(version: Option<String>) -> bool {
    version.and_then(|v| v.split('.').next()?.parse::<u32>().ok()).is_some_and(|major| major >= 7)
}

/// The project's own TypeScript 7 `tsc` (`node_modules/.bin`) at `root` or above, never above `within`.
fn project_tsc(root: &Path, within: &Path) -> Option<PathBuf> {
    // A project's `.bin/tsc` may be a script (pnpm), so its version is the package's beside it.
    root.ancestors().take_while(|d| d.starts_with(within))
        .find(|d| d.join("node_modules/.bin/tsc").is_file() && major_seven(package_dir_version(&d.join("node_modules/typescript"))))
        .map(|d| d.join("node_modules/.bin/tsc"))
}

/// The project's own program `provider` would run for workspace `root` in a folder the user trusts, and runs without
/// elsewhere (typescript-go's `node_modules/.bin/tsc`), as the folder-trust dialog says it. Reads files: call off the
/// UI thread.
pub fn untrusted_program(provider: &Provider, root: &Path) -> Option<&'static str> {
    (provider.id == "typescript-go" && project_tsc(root, root).is_some()).then_some("typescript-go would run this project's own TypeScript compiler (node_modules/.bin/tsc)")
}

/// typescript-go's line for Server Details: that the project's own `tsc` is not run in a folder that is not trusted
/// (empty otherwise).
fn go_tools(root: &Path, _: &Value, _: Option<&std::ffi::OsStr>, trusted: Option<&Path>) -> Result<String, String> {
    Ok(match project_tsc(root, root).filter(|_| trusted.is_none()) {
        Some(tsc) => format!("Project tools: the project's own `tsc` ({}) is not run, because this folder is not trusted; open the folder and trust it (Restricted in the status bar, or Trust Project Tools in This Folder) to use it", tsc.display()),
        None => String::new(),
    })
}

/// The `version` in the `package.json` of the npm package in `dir`.
fn package_dir_version(dir: &Path) -> Option<String> {
    let json: Value = serde_json::from_slice(&lenz_content::theme::read_bounded(&dir.join("package.json")).ok()?).ok()?;
    json["version"].as_str().map(str::to_owned)
}

/// TypeScript and JavaScript: one server for the outermost `tsconfig.json`, `jsconfig.json` or `package.json`
/// under the browsing root (tsserver finds nested project configurations itself, so nested ones share it); else
/// that browsing root; without one, the nearest such file's folder, else the file's.
fn typescript_root(file: &Path, browse: Option<&Path>, bound: Option<&Path>) -> Option<PathBuf> {
    // A dependency (in some project's `node_modules`) belongs to that project's server, not one of its own.
    // Never above the lookup bound (the browsing root holding it, else its own folder).
    let limit = bound.or(browse.filter(|b| file.starts_with(b))).or(file.parent());
    if let Some(project) = file.ancestors().find(|d| d.file_name().is_some_and(|n| n == "node_modules")).and_then(Path::parent).filter(|p| limit.is_some_and(|l| p.starts_with(l))) {
        return typescript_root(&project.join("package.json"), browse, bound);
    }
    let browse = browse.filter(|b| file.starts_with(b));
    let marked = |d: &Path| ["tsconfig.json", "jsconfig.json", "package.json"].iter().any(|m| d.join(m).is_file());
    let mut dirs = folders(file, bound.or(browse)).filter(|d| marked(d));
    match browse {
        Some(b) => Some(dirs.last().unwrap_or(b).to_owned()),
        None => dirs.next().or(file.parent()).map(Path::to_owned),
    }
}

/// JDT LS's workspace: the outermost Maven, Gradle or Eclipse project file under the browsing root (it imports
/// nested modules itself), else that browsing root; without one, the nearest, followed up through parent Maven or
/// Gradle builds, but only through folders no other account can write to whose build files the opened file's owner
/// owns, and no higher than `bound` (the trusted folder holding the file; none: its own folder); else the file's
/// folder.
fn java_root(file: &Path, browse: Option<&Path>, bound: Option<&Path>) -> Option<PathBuf> {
    const BUILDS: [&str; 6] = ["pom.xml", "build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts", ".project"];
    let browse = browse.filter(|b| file.starts_with(b));
    let marked = |d: &Path| BUILDS.iter().any(|m| d.join(m).is_file());
    match browse {
        Some(b) => Some(file.ancestors().skip(1).take_while(|d| d.starts_with(b)).filter(|d| marked(d)).last().unwrap_or(b).to_owned()),
        None => {
            // No folder chose the project: a build another account plants above the file (in /tmp) is never adopted.
            let owner = file.ancestors().find_map(owner_of);
            let own = |d: &&Path| closed_folder(d) && BUILDS.iter().map(|m| d.join(m)).filter(|f| f.symlink_metadata().is_ok()).all(|f| owned_by(&f, owner));
            // Never above the trusted folder holding the file (none: its own folder).
            let within = |d: &&Path| bound.or(file.parent()).is_some_and(|b| d.starts_with(b));
            let nearest = file.ancestors().skip(1).take_while(own).take_while(within).find(|d| marked(d));
            let parent_build = |d: &&Path| ["pom.xml", "settings.gradle", "settings.gradle.kts"].iter().any(|m| d.join(m).is_file());
            let outer = nearest.and_then(|n| n.ancestors().skip(1).take_while(|d| own(d) && within(d) && parent_build(d)).last());
            outer.or(nearest).or(file.parent()).map(Path::to_owned)
        }
    }
}

/// The account owning `path` (Unix), `None` elsewhere or when it cannot be read.
pub(crate) fn owner_of(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    { std::fs::metadata(path).ok().map(|m| std::os::unix::fs::MetadataExt::uid(&m)) }
    #[cfg(not(unix))]
    { let _ = path; None }
}

/// Whether `path` itself (a link is not followed) belongs to `owner` and no other account can write to it (a link's
/// own mode says nothing).
fn owned_by(path: &Path, owner: Option<u32>) -> bool {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; std::fs::symlink_metadata(path).is_ok_and(|m| Some(m.uid()) == owner && (m.file_type().is_symlink() || m.mode() & 0o002 == 0)) }
    #[cfg(not(unix))]
    { let _ = (path, owner); true }
}

/// Whether only its owner and group can write to folder `dir` (every account can write to `/tmp`).
pub(crate) fn closed_folder(dir: &Path) -> bool {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; std::fs::metadata(dir).is_ok_and(|m| m.mode() & 0o002 == 0) }
    #[cfg(not(unix))]
    { let _ = dir; true }
}

/// A stable name for a server's workspace-data folder: its root and launch (FNV-1a), so different projects or
/// launch configurations never share one.
pub fn data_folder(root: &Path, launch: &Launch) -> String {
    // An explicit serialization (not a Debug format, which may change), so the folder stays the same.
    let mut text = format!("{}\0{}", root.display(), launch.executable.display());
    for a in &launch.args {
        text += &format!("\0a{a}");
    }
    for (k, v) in &launch.env {
        text += &format!("\0e{k}={v}");
    }
    let h = fnv(&text);
    let name = root.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    format!("{name}-{h:016x}")
}

/// Where a file outside the project comes from, as far as its path says, by the origins of the provider for its
/// language.
pub fn origin(path: &Path, language: Option<Language>) -> &'static str {
    let s = path.to_string_lossy();
    // A file no provider reads (RBS signatures) belongs to the provider that navigates into its kind.
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let provider = language.and_then(for_language).map(|(_, p)| p).or_else(|| PROVIDERS.iter().find(|p| p.navigates.contains(&extension)));
    provider.and_then(|p| p.origins.iter().find(|(fragment, _)| s.contains(fragment))).map_or(OUTSIDE, |(_, o)| o)
}

/// The origin of a file outside the project that no provider recognises.
pub const OUTSIDE: &str = "outside the project";

/// Whether `reported` (what a provider says its version is) is the version `tested`: a word of it (parentheses
/// aside) equal to it, or to it followed by a pre-release or build suffix.
pub fn is_tested(reported: &str, tested: &str) -> bool {
    tested.split(" or ").any(|tested| reported.split_whitespace().any(|w| w.trim_matches(['(', ')']).trim_start_matches('v').split(['-', '+']).next() == Some(tested)))
}

/// The `version` in the `package.json` of npm package `name` holding `executable` (symlinks resolved).
pub fn package_version(executable: &Path, name: &str) -> Option<String> {
    let real = std::fs::canonicalize(executable).ok()?;
    real.ancestors().skip(1).take(4).find_map(|dir| {
        let json: Value = serde_json::from_slice(&lenz_content::theme::read_bounded(&dir.join("package.json")).ok()?).ok()?;
        (json["name"] == name).then(|| json["version"].as_str().map(str::to_owned)).flatten()
    })
}

/// The Go workspace of `file`: the nearest `go.work` above it, else the nearest `go.mod`, never above the browsing
/// root (without one, its own folder).
fn go_root(file: &Path, browse: Option<&Path>) -> Option<PathBuf> {
    let dirs: Vec<&Path> = folders(file, browse).collect();
    dirs.iter().find(|d| d.join("go.work").is_file()).or_else(|| dirs.iter().find(|d| d.join("go.mod").is_file())).map(|d| d.to_path_buf())
}

/// The workspace that holds `file`, else its package.
fn blood_root(file: &Path, browse: Option<&Path>) -> Option<PathBuf> {
    let dirs: Vec<&Path> = folders(file, browse).collect();
    ["workspace.blood", "package.blood"].iter().find_map(|manifest| dirs.iter().find(|d| d.join(manifest).is_file())).map(|d| d.to_path_buf())
}

/// rust-analyzer's discovery as Cargo defines it: the nearest `rust-project.json` above any manifest; else the
/// nearest `Cargo.toml`'s package and the workspace that owns it (its `package.workspace`, else the first
/// enclosing `[workspace]` whose `members` include it and `exclude` does not); a package no workspace claims is
/// its own root. Never above the browsing root (without one, the file's own folder): a workspace above it is not
/// followed, and the package is then its own root.
fn rust_root(file: &Path, browse: Option<&Path>) -> Option<PathBuf> {
    let manifest = |dir: &Path| -> Option<toml::Table> { std::fs::read_to_string(dir.join("Cargo.toml")).ok()?.parse().ok() };
    let bound = browse.filter(|b| file.starts_with(b)).or(file.parent())?;
    let mut dirs = folders(file, browse);
    let (package, table) = loop {
        let dir = dirs.next()?;
        if dir.join("rust-project.json").is_file() {
            return Some(dir.to_owned());
        }
        if let Some(t) = manifest(dir) {
            break (dir.to_owned(), t);
        }
    };
    if table.contains_key("workspace") {
        return Some(package);
    }
    if let Some(ws) = table.get("package").and_then(|p| p.get("workspace")).and_then(|w| w.as_str()) {
        let ws = normalize(&package.join(ws));
        return Some(if ws.starts_with(bound) { ws } else { package });
    }
    for dir in package.ancestors().skip(1).take_while(|d| d.starts_with(bound)) {
        let Some(ws) = manifest(dir).and_then(|t| t.get("workspace").cloned()) else { continue };
        let Ok(rel) = package.strip_prefix(dir) else { break };
        let listed = |key: &str| ws.get(key).and_then(|m| m.as_array()).is_some_and(|m| m.iter().filter_map(|p| p.as_str()).any(|p| glob(p, rel)));
        // Cargo uses the first workspace above a package; one that does not list it leaves it on its own.
        return Some(if listed("members") && !listed("exclude") { dir.to_owned() } else { package });
    }
    Some(package)
}

/// Whether `path` matches a Cargo member pattern (`*` within a segment, `**` none here).
fn glob(pattern: &str, path: &Path) -> bool {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let pats: Vec<&str> = pattern.trim_end_matches('/').split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    pats.len() == parts.len() && pats.iter().zip(&parts).all(|(p, s)| segment(p, s))
}

pub(crate) fn segment(pattern: &str, s: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == s,
        Some((head, tail)) => s.strip_prefix(head).is_some_and(|rest| (0..=rest.len()).filter(|&i| rest.is_char_boundary(i)).any(|i| segment(tail, &rest[i..]))),
    }
}

pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// The executable named `name` on `path` (a `PATH` value: the launch's own, else the reader's), or `name`
/// itself when it is a path. Shell startup files are never read.
/// The server commands Lenz runs when the user picks the item carrying one (user decision 2026-10-25): servers that
/// apply completion, fixes or organize imports only through their own command, which sends the edit back. The edit
/// is then accepted only for the open file at the version the command was sent for. Every other command is refused.
const COMMANDS: &[(&str, &[&str])] = &[
    ("kotlin-lsp", &["jetbrains.kotlin.completion.apply", "applyModCommand", "kotlin.organize.imports"]),
];

/// Whether Lenz runs `command` for provider `id`.
pub fn runs_command(id: &str, command: &str) -> bool {
    COMMANDS.iter().any(|(p, commands)| *p == id && commands.contains(&command))
}

/// The environment of the Ruby programs that Lenz starts for a file in `dir` (erb_lint, haml-lint): Ruby LSP's, so that one
/// setting selects the Ruby of all of them, with the Ruby chosen for that folder. Laid over Lenz's own environment; empty
/// when neither sets anything.
pub fn ruby_provider_env(settings: &Settings, dir: &Path) -> Vec<(String, String)> {
    PROVIDERS.iter().find(|p| p.id == "ruby-lsp").map(|p| settings.launch_in(p, dir, None).env).unwrap_or_default()
}

/// The environment the settings of language server `id` give; empty when they set none.
pub fn provider_env(settings: &Settings, id: &str) -> Vec<(String, String)> {
    match PROVIDERS.iter().find(|p| p.id == id) {
        Some(p) => settings.launch(p).env,
        // A language whose server Lenz does not run has an entry for its tools alone (`cpp`).
        None => settings.providers.get(id).map(|s| s.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
    }
}

/// The `PATH` in `env`, as [`find_executable`] takes it.
pub fn path_in(env: &[(String, String)]) -> Option<&std::ffi::OsStr> {
    env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| std::ffi::OsStr::new(v.as_str()))
}

pub fn find_executable(name: &Path, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if name.components().count() > 1 {
        return name.is_file().then(|| name.to_owned());
    }
    let inherited = std::env::var_os("PATH");
    // An empty entry would mean the current directory: never searched.
    std::env::split_paths(path.or(inherited.as_deref())?).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Where a server's program is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    At(PathBuf),
    /// The server that an installed VS Code ships, run with this `node`, and what says its version.
    Bundled { script: PathBuf, version: String, node: PathBuf },
}

/// The program that `launch` starts for the workspace `root`, or why there is none. It starts nothing: what Lenz says
/// about a server before its start comes from here too.
pub fn program(provider: &'static Provider, root: &Path, launch: &Launch) -> Result<Program, String> {
    if let Some(why) = &launch.lacks { return Err(why.clone()) }
    let mut launch = std::borrow::Cow::Borrowed(launch);
    // The one that Lenz installed was deleted by hand: as if it had not been installed.
    if !launch.executable.is_file() && super::installer::kept(provider.id, &launch.executable) { launch.to_mut().executable = provider.executable.into() }
    let usual = launch.executable == Path::new(provider.executable);
    // Its own lookup for this workspace (typescript-go: the project's tsc, in a trusted folder) when the settings
    // name none. It searches PATH too, for a version it can run.
    if let Some(locate) = provider.locate.filter(|_| usual) { return locate(root, &launch).map(Program::At) }
    let found = if usual && provider.id == "rust-analyzer" { crate::run_config::rust::analyzer_on_path(&launch)? } else { find_executable(&launch.executable, launch.path()) };
    if let Some(found) = found { return Ok(Program::At(found)) }
    // Not on PATH and not named in the settings: the server an installed VS Code ships, run with `node`.
    if let Some((script, version)) = provider.bundled.filter(|_| usual).and_then(|s| bundled_server(&VSCODE_EXTENSIONS, s)) {
        return match find_executable(Path::new("node"), launch.path()) {
            Some(node) => Ok(Program::Bundled { script, version, node }),
            None => Err(format!("VS Code's built-in server ({}) needs Node.js, and `node` was not found on PATH (set `env.PATH` for it in providers.json if your shell adds it)", script.display())),
        };
    }
    let path = launch.path().map_or_else(|| std::env::var_os("PATH").unwrap_or_default(), |p| p.to_owned());
    let searched = std::env::split_paths(&path).count();
    Err(format!("`{}` was not found on PATH ({searched} directories searched; the reader does not read shell startup files, so set `executable` or `env.PATH` for it in providers.json if your shell adds it)", launch.executable.display()))
}

/// How a server is launched, as settings make it: part of a server's identity, so a change starts another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Launch {
    pub executable: PathBuf,
    pub args: Vec<String>,
    /// Variables set on top of the reader's own environment.
    pub env: Vec<(String, String)>,
    /// The opened folder holding the workspace, when the user trusts its project tools: the project's own programs
    /// (typescript-go's `node_modules/.bin/tsc`, a configured Python environment's interpreter) may run, found no
    /// higher than it. `None`: only PATH and these settings.
    pub trusted: Option<PathBuf>,
    /// Why the version that the user chose for this workspace cannot run it, with what helps.
    pub lacks: Option<String>,
}

impl Launch {
    /// The `PATH` the server is looked up on and runs with.
    pub fn path(&self) -> Option<&std::ffi::OsStr> {
        self.env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| std::ffi::OsStr::new(v.as_str()))
    }

    /// Gives the server the version `home` of `environment`, as far as it `takes` it.
    fn run_on(&mut self, environment: &environment::Environment, takes: &Takes, home: &Home, look: &Look) {
        environment.lay(home, look, &mut self.env);
        if let Takes::Program(program) = takes {
            match program(home, look, self) { Ok(program) => self.executable = program, Err(why) => self.lacks = Some(why) }
        }
    }
}

/// Explicit provider settings, kept outside any checkout: per provider, its launch (executable, arguments,
/// environment), its own settings, workspace-root overrides and the browsing roots it is disabled for.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub providers: std::collections::BTreeMap<String, ProviderSettings>,
    /// Folders (canonical paths) whose project tools the user trusts to run, with every folder inside them (Trust,
    /// Trust Parent Folder, Trust Project Tools in This Folder).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub trusted: std::collections::BTreeSet<PathBuf>,
    /// Folders (canonical paths) the user chose to keep restricted (Stay Restricted, Stop Trusting Project Tools in
    /// This Folder): never asked about again.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub declined: std::collections::BTreeSet<PathBuf>,
    /// What the user chose to run projects with, as saved: by folder (its links resolved), then by language (`ruby`, `go`,
    /// …), `environment` with an installed version's folder or its program, or [`AUTOMATIC`], `runner` with the id of the
    /// framework that runs its tests, or the same word, and `starts_with` with what the command of such a one begins with, by
    /// its id. What another version of Lenz keeps here stays as it is.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub tools: Value,
}

/// The environment chosen for a language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// What Lenz finds by itself, although a folder above has a choice.
    Automatic,
    At(PathBuf),
}

/// What a folder has chosen itself for a language; what is around it has no part in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    pub environment: Option<Chosen>,
    /// The id of a test framework, or [`AUTOMATIC`].
    pub runner: Option<String>,
    /// What the command of a test framework begins with, by its id.
    pub starts_with: std::collections::BTreeMap<String, String>,
}

/// [`Chosen::Automatic`] in the settings.
pub(crate) const AUTOMATIC: &str = "automatic";

/// What the user decided about a folder's project tools: the nearest of it and the folders holding it that the user
/// trusted or kept restricted decides; neither, it was never asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Trusted,
    Declined,
    Unasked,
}

/// A gated server's or tool's status in a folder that is not trusted (Restricted mode).
pub const RESTRICTED: &str = "Off until you trust this folder";

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<PathBuf>,
    /// Node.js used only for Pyright; leaves the original executable and environment intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<PathBuf>,
    /// Java: Microsoft's java-debug, a jar that Eclipse JDT LS runs. JavaScript and TypeScript: js-debug's `dapDebugServer.js`.
    /// Go: Delve's `dlv`. Rust, C, C++ and Blood: LLDB's `lldb-dap`, or GDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debugger: Option<PathBuf>,
    /// `gdb`: Rust's, or C's and C++'s, programs are debugged by GDB in place of LLDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debugger_name: Option<String>,
    /// Arguments instead of the provider's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    /// Environment variables added to the reader's (for example `PATH`, `JAVA_HOME`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
    /// The provider's own settings: merged over its `initializationOptions` and answered to
    /// `workspace/configuration` for its section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Value>,
    /// Resolved language-server workspace root → initialization settings merged over the global settings.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub projects: std::collections::BTreeMap<PathBuf, serde_json::Value>,
    /// Browsing roots for which it is not used.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub disabled: std::collections::BTreeSet<PathBuf>,
    /// Browsing root → the workspace root to use for its files.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub roots: std::collections::BTreeMap<PathBuf, PathBuf>,
}

impl Settings {
    pub fn has_project(&self, provider: &str, root: &Path) -> bool {
        self.providers.get(provider).is_some_and(|s| s.projects.contains_key(root))
    }

    pub fn ruby_tooling_excluded(&self, root: &Path) -> bool {
        let Some((_, ruby)) = for_language(Language::Ruby) else { return false };
        let options = self.initialization(ruby, Some(root));
        let excluded = options["indexing"]["excludedGems"].as_array();
        let included = options["indexing"]["includedGems"].as_array();
        RUBY_TOOLING_GEMS.iter().all(|gem|
            excluded.is_some_and(|list| list.iter().any(|v| v.as_str() == Some(gem)))
            && !included.is_some_and(|list| list.iter().any(|v| v.as_str() == Some(gem))))
    }

    /// Settings from `file` (JSON, at most 64 KiB); a missing or malformed file is no settings.
    pub fn read(file: &Path) -> Self {
        lenz_content::theme::read_bounded(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Writes the whole file, over what others wrote to it: for the files of tests. The user's is changed by [`Edit`].
    pub fn save(&self, file: &Path) -> bool {
        let Some(dir) = file.parent() else { return false };
        std::fs::create_dir_all(dir).is_ok() && serde_json::to_vec_pretty(self).is_ok_and(|json| write_private(file, &json, || Ok(())).is_ok())
    }

    /// How `provider` is launched: its defaults, overridden by these settings.
    pub fn launch(&self, provider: &Provider) -> Launch {
        let s = self.providers.get(provider.id);
        let mut launch = Launch {
            executable: s.and_then(|s| s.executable.clone()).unwrap_or_else(|| provider.executable.into()),
            args: s.and_then(|s| s.args.clone()).unwrap_or_else(|| provider.args.iter().map(|a| a.to_string()).collect()),
            env: s.map(|s| s.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default(),
            trusted: None, lacks: None,
        };
        if super::installer::node_package(provider.id).is_some()
            && let Some(bin) = s.and_then(|s| s.node.as_deref()).and_then(Path::parent)
        {
            if provider.id == "pyright" && launch.executable == Path::new(provider.executable) {
                launch.executable = bin.join(if cfg!(windows) { "pyright-langserver.cmd" } else { "pyright-langserver" });
            }
            let inherited = std::env::var_os("PATH");
            let path = launch.path().or(inherited.as_deref());
            if let Ok(path) = std::env::join_paths(std::iter::once(bin.to_owned()).chain(path.into_iter().flat_map(std::env::split_paths))) {
                launch.env.retain(|(key, _)| key != "PATH");
                launch.env.push(("PATH".into(), path.to_string_lossy().into_owned()));
            }
        }
        launch
    }

    /// How `provider` is launched for the workspace `root`: [`Self::launch`] with the version that the user chose for it,
    /// trusting the project's own tools found no higher than `trusted` (the workspace's [`trusted_bound`]; `None`: the user
    /// does not trust it).
    pub fn launch_in(&self, provider: &Provider, root: &Path, trusted: Option<&Path>) -> Launch {
        let home = lenz_content::dirs::home().map(PathBuf::from).unwrap_or_default();
        self.launched(provider, trusted, &Look::here(root, root, &home))
    }

    fn launched(&self, provider: &Provider, trusted: Option<&Path>, look: &Look) -> Launch {
        let mut launch = Launch { trusted: trusted.map(Path::to_owned), ..self.launch(provider) };
        let Some((environment, takes)) = of_server(provider.id) else { return launch };
        match (self.chosen(environment, look.dir), takes) {
            (Err(why), _) => launch.lacks = Some(why),
            (Ok(None), _) | (_, Takes::Setting(_)) => {}
            (Ok(Some(home)), takes) => launch.run_on(environment, takes, &home, look),
        }
        launch
    }

    /// Why the server of `provider` cannot run on the version `home`, if so.
    pub(crate) fn lacks(&self, provider: &Provider, home: &Home, look: &Look) -> Option<String> {
        let (environment, takes) = of_server(provider.id)?;
        let mut launch = self.launch(provider);
        launch.run_on(environment, takes, home, look);
        launch.lacks
    }

    /// The version of `environment` that the user chose for the folder `dir`, for a program that Lenz starts by itself. One of
    /// the project's own (its `.venv`) is a program of the project: it counts only in a folder that the user trusts. `Err`: it
    /// is gone.
    pub(crate) fn chosen(&self, environment: &environment::Environment, dir: &Path) -> Result<Option<Home>, String> {
        self.chosen_from(environment, dir, &lenz_content::dirs::home().map(PathBuf::from).unwrap_or_default())
    }

    fn chosen_from(&self, environment: &environment::Environment, dir: &Path, user: &Path) -> Result<Option<Home>, String> {
        let Some((folder, Chosen::At(path))) = self.environment(environment.key, dir) else { return Ok(None) };
        let home = environment.at(&path).map_err(|why| environment.gone(&path, dir, why))?;
        Ok((!self.withholds(environment, folder, &path, &home, dir, user)).then_some(home))
    }

    /// Whether the version `home`, chosen as `path` for `folder`, is kept from the programs that Lenz starts by itself in
    /// `dir`: it is in the project, or an environment beside it in a folder around it, and the user does not trust `dir`.
    /// What stands in the home folder `user` itself is the user's own.
    pub(crate) fn withholds(&self, environment: &environment::Environment, folder: &Path, path: &Path, home: &Home, dir: &Path, user: &Path) -> bool {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
        let (dir, place, user) = (real(dir), real(&home.folder), real(user));
        let around = environment.of_project.is_some() && place.parent().is_some_and(|d| d.parent().is_some() && dir.starts_with(d) && !user.starts_with(d));
        (around || path.starts_with(folder) || place.starts_with(folder)) && self.trust(&dir) != Trust::Trusted
    }

    /// The environment chosen for `language` in the nearest folder at or above `dir` that has a choice, and that folder.
    pub fn environment(&self, language: &str, dir: &Path) -> Option<(&Path, Chosen)> {
        let (folder, chosen) = self.nearest(language, dir, |tools| tools.get("environment"))?;
        Some((folder, if chosen == AUTOMATIC { Chosen::Automatic } else { Chosen::At(folder.join(chosen)) }))
    }

    /// The same for the framework that runs its tests: its id, or [`AUTOMATIC`].
    pub fn runner(&self, language: &str, dir: &Path) -> Option<(&Path, &str)> {
        self.nearest(language, dir, |tools| tools.get("runner"))
    }

    /// The same for what the command of the framework `runner` begins with.
    pub fn starts_with(&self, language: &str, runner: &str, dir: &Path) -> Option<(&Path, &str)> {
        self.nearest(language, dir, |tools| tools.get("starts_with")?.get(runner))
    }

    /// The text that `of` finds among the choices for `language` in the nearest folder at or above `dir` that has it, and that
    /// folder.
    fn nearest<'a>(&'a self, language: &str, dir: &Path, of: impl Fn(&'a Value) -> Option<&'a Value>) -> Option<(&'a Path, &'a str)> {
        let folders = self.tools.as_object()?;
        let real = std::fs::canonicalize(dir);
        let dir = real.as_deref().unwrap_or(dir);
        let around = folders.iter().map(|(folder, languages)| (Path::new(folder), languages)).filter(|(folder, _)| folder.is_absolute() && dir.starts_with(folder));
        around.filter_map(|(folder, languages)| Some((folder, of(languages.get(language)?)?.as_str().filter(|e| !e.is_empty())?)))
            .max_by_key(|(folder, _)| folder.components().count())
    }

    /// What `folder` has chosen itself for `language`.
    pub fn own_tools(&self, language: &str, folder: &Path) -> Tools {
        let real = std::fs::canonicalize(folder);
        let folder = real.as_deref().unwrap_or(folder);
        let ids = folder.to_str().and_then(|key| self.tools.get(key)?.get(language)?.get("starts_with")?.as_object());
        Tools {
            environment: self.environment(language, folder).filter(|(of, _)| *of == folder).map(|(_, chosen)| chosen),
            runner: self.runner(language, folder).filter(|(of, _)| *of == folder).map(|(_, id)| id.to_owned()),
            starts_with: ids.into_iter().flatten().filter_map(|(id, text)| Some((id.clone(), text.as_str().filter(|t| !t.is_empty())?.to_owned()))).collect(),
        }
    }

    /// What the user decided about folder `real` (a canonical path): see [`Trust`].
    pub fn trust(&self, real: &Path) -> Trust {
        match real.ancestors().find(|d| self.declined.contains(*d) || self.trusted.contains(*d)) {
            Some(d) if self.declined.contains(d) => Trust::Declined,
            Some(_) => Trust::Trusted,
            None => Trust::Unasked,
        }
    }

    /// The trusted folder deciding that `real` (a canonical path) is trusted, if it is.
    pub fn trusted_folder<'a>(&self, real: &'a Path) -> Option<&'a Path> {
        real.ancestors().find(|d| self.declined.contains(*d) || self.trusted.contains(*d)).filter(|d| !self.declined.contains(*d))
    }

    /// Trust `folder` (a canonical path), or keep it restricted: a folder is in one set at most, and the answer
    /// replaces those given for folders inside it (Trust Parent Folder after Stay Restricted trusts the folder too).
    pub fn set_trust(&mut self, folder: PathBuf, trusted: bool) {
        self.trusted.retain(|d| !d.starts_with(&folder));
        self.declined.retain(|d| !d.starts_with(&folder));
        if trusted { self.trusted.insert(folder); } else { self.declined.insert(folder); }
    }

    /// Keep `folder` (a canonical path) restricted as the dialog's Stay Restricted does: the answers given for
    /// folders inside it stay, so a stray Enter on a parent folder does not undo the trust of the projects in it.
    pub fn stay_restricted(&mut self, folder: PathBuf) {
        self.trusted.remove(&folder);
        self.declined.insert(folder);
    }

    /// `provider`'s `initializationOptions`: [`Self::given`], with the version that the user chose for `root`.
    pub fn initialization(&self, provider: &Provider, root: Option<&Path>) -> serde_json::Value {
        let mut options = self.given(provider, root);
        if let (Some(root), Some((environment, Takes::Setting(name)))) = (root, of_server(provider.id)) && let Ok(Some(home)) = self.chosen(environment, root) {
            options[*name] = json!(home.program);
        }
        options
    }

    /// `provider`'s defaults with the user's settings merged over them, object by object (a user's `settings.java.format`
    /// keeps the default `settings.java.autobuild`), whatever version is chosen for `root`.
    pub(crate) fn given(&self, provider: &Provider, root: Option<&Path>) -> serde_json::Value {
        fn merge(into: &mut serde_json::Value, from: serde_json::Value) {
            match (into, from) {
                (serde_json::Value::Object(o), serde_json::Value::Object(f)) => {
                    for (k, v) in f {
                        merge(o.entry(k).or_insert(serde_json::Value::Null), v);
                    }
                }
                (into, from) => *into = from,
            }
        }
        let mut options = (provider.initialization)();
        if let Some(user) = self.providers.get(provider.id).and_then(|s| s.settings.clone()) {
            merge(&mut options, user);
        }
        if let Some(project) = root.and_then(|root| self.providers.get(provider.id)?.projects.get(root)) {
            merge(&mut options, project.clone());
        }
        options
    }

    /// The answer to `workspace/configuration` for `section` (dotted): the provider's settings as initialized
    /// (its defaults with the user's merged over them) under it; nothing for other sections.
    pub fn configuration(&self, provider: &Provider, root: Option<&Path>, section: Option<&str>) -> serde_json::Value {
        let settings = (provider.answer)((provider.withheld)(self.initialization(provider, root)), root);
        let rest = match section {
            None => return settings,
            Some(s) if s == provider.config_section => return settings,
            Some(s) => s.strip_prefix(provider.config_section).and_then(|r| r.strip_prefix('.')),
        };
        // A further section it reads: the user's settings under its key, else none of its own (an empty object).
        if rest.is_none() && let Some(s) = section {
            if settings.get(s).is_none() && let Some(computed) = (provider.computed)(s, root) {
                return computed;
            }
            let (key, rest) = s.split_once('.').map_or((s, None), |(k, r)| (k, Some(r)));
            if let Some((_, object)) = provider.sections.iter().find(|(k, _)| *k == key) {
                let own = settings.get(key).cloned().unwrap_or_else(|| if *object { serde_json::json!({}) } else { serde_json::Value::Null });
                return match rest {
                    None => own,
                    Some(r) => r.split('.').try_fold(&own, |v, k| v.get(k)).cloned().unwrap_or(serde_json::Value::Null),
                };
            }
        }
        rest.and_then(|r| r.split('.').try_fold(&settings, |v, k| v.get(k))).cloned().unwrap_or(serde_json::Value::Null)
    }

    /// Whether `provider` is disabled for browsing root `browse`.
    pub fn disabled(&self, provider: &Provider, browse: Option<&Path>) -> bool {
        browse.is_some_and(|b| self.providers.get(provider.id).is_some_and(|s| s.disabled.contains(b)))
    }

    /// The overriding workspace root for `file` under browsing root `browse`, if one is set.
    pub fn root_override(&self, provider: &Provider, browse: Option<&Path>, file: &Path) -> Option<PathBuf> {
        let browse = browse.filter(|b| file.starts_with(b))?;
        self.providers.get(provider.id)?.roots.get(browse).cloned()
    }
}

/// Default tooling exclusions; explicit global/project arrays override these. Project files stay indexed.
pub const RUBY_TOOLING_GEMS: &[&str] = &[
    "parser", "ast", "rubocop", "rubocop-ast", "rubocop-capybara", "rubocop-discourse",
    "rubocop-factory_bot", "rubocop-rails", "rubocop-rspec", "rubocop-rspec_rails", "syntax_tree",
];

pub fn exclude_ruby_tooling(file: &Path, root: &Path) -> Result<(), String> {
    set_ruby_tooling_excluded(file, root, true)
}

pub fn set_ruby_tooling_excluded(file: &Path, root: &Path, enabled: bool) -> Result<(), String> {
    if root.join(".index.yml").exists() {
        return Err("Ruby LSP reads this project's .index.yml instead of editor indexing settings. Migrate that file before applying project exclusions.".into());
    }
    let key = root.to_str().ok_or("Project path must be valid UTF-8")?;
    update_settings(file, "ruby-lsp", "Ruby project", |provider| {
        let typed = serde_json::from_value::<ProviderSettings>(Value::Object(provider.clone()))
            .map_err(|e| format!("Invalid Ruby provider settings: {e}"))?;
        let settings = Settings { providers: [("ruby-lsp".into(), typed)].into_iter().collect(), ..Settings::default() };
        let (_, ruby) = for_language(Language::Ruby).ok_or("Ruby provider is unavailable")?;
        let options = settings.initialization(ruby, Some(root));
        let indexing = options.get("indexing");
        if indexing.is_some_and(|v| !v.is_object()) {
            return Err("Ruby indexing settings must be an object".into());
        }
        let strings = |name: &str| -> Result<Vec<String>, String> {
            match indexing.and_then(|i| i.get(name)) {
                None => Ok(Vec::new()),
                Some(Value::Array(values)) => values.iter().map(|v| v.as_str().map(str::to_owned).ok_or_else(|| format!("{name} must contain only gem names"))).collect(),
                _ => Err(format!("{name} must be an array of gem names")),
            }
        };
        let mut excluded = strings("excludedGems")?;
        let mut included = strings("includedGems")?;
        let restore = included.iter().any(|g| RUBY_TOOLING_GEMS.contains(&g.as_str()));
        if enabled {
            included.retain(|g| !RUBY_TOOLING_GEMS.contains(&g.as_str()));
            for &gem in RUBY_TOOLING_GEMS {
                if !excluded.iter().any(|g| g == gem) { excluded.push(gem.into()); }
            }
        } else {
            excluded.retain(|g| !RUBY_TOOLING_GEMS.contains(&g.as_str()));
        }
        let projects = provider.entry("projects").or_insert_with(|| json!({})).as_object_mut().ok_or("projects must be an object")?;
        let project = projects.entry(key).or_insert_with(|| json!({})).as_object_mut().ok_or("Project settings must be an object")?;
        let indexing = project.entry("indexing").or_insert_with(|| json!({})).as_object_mut().ok_or("Project indexing settings must be an object")?;
        indexing.insert("excludedGems".into(), json!(excluded));
        if enabled && restore { indexing.insert("includedGems".into(), json!(included)); }
        Ok(())
    })
}

/// Activate `profiles` (none: the default ones) for JDT LS's Maven import of `root`: write them to `xml` and point the
/// project's `java.configuration.maven.globalSettings` at it, or with none remove both. Refused when the user's own
/// settings name another file there: theirs stays.
pub fn set_maven_profiles(file: &Path, root: &Path, xml: &Path, profiles: &[String]) -> Result<(), String> {
    let key = root.to_str().ok_or("Project path must be valid UTF-8")?;
    let xml_text = xml.to_str().ok_or("Lenz's settings folder must be a UTF-8 path")?.to_owned();
    update_settings(file, "jdtls", "Java project", |provider| {
        let typed = serde_json::from_value::<ProviderSettings>(Value::Object(provider.clone())).map_err(|e| format!("Invalid JDT LS provider settings: {e}"))?;
        let settings = Settings { providers: [("jdtls".into(), typed)].into_iter().collect(), ..Settings::default() };
        if maven_settings_owner(&settings, root, xml) == Some(false) { return Err(OWN_MAVEN_SETTINGS.into()); }
        let projects = provider.entry("projects").or_insert_with(|| json!({})).as_object_mut().ok_or("projects must be an object")?;
        let project = projects.entry(key).or_insert_with(|| json!({})).as_object_mut().ok_or("Project settings must be an object")?;
        let mut node = project;
        for name in ["settings", "java", "configuration"] {
            node = node.entry(name).or_insert_with(|| json!({})).as_object_mut().ok_or("Project JDT LS settings must be objects")?;
        }
        let maven = node.entry("maven").or_insert_with(|| json!({})).as_object_mut().ok_or("Project Maven settings must be an object")?;
        if profiles.is_empty() {
            maven.remove("globalSettings");
            let _ = std::fs::remove_file(xml);
        } else {
            if let Some(parent) = xml.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?; }
            std::fs::write(xml, super::maven::settings_xml(profiles)).map_err(|e| format!("Cannot write {}: {e}", xml.display()))?;
            maven.insert("globalSettings".into(), json!(xml_text));
        }
        // Empty objects left by a removal go too.
        prune(provider.get_mut("projects").and_then(|p| p.get_mut(key)));
        if provider.get("projects").and_then(|p| p.get(key)).is_some_and(|p| p.as_object().is_some_and(serde_json::Map::is_empty)) {
            provider.get_mut("projects").and_then(Value::as_object_mut).map(|p| p.remove(key));
        }
        if provider.get("projects").is_some_and(|p| p.as_object().is_some_and(serde_json::Map::is_empty)) { provider.remove("projects"); }
        Ok(())
    })
}

/// Why Maven Profiles… cannot change a project: the user's settings name their own Maven settings file.
pub const OWN_MAVEN_SETTINGS: &str = "Your provider settings set java.configuration.maven.globalSettings for this project; Lenz leaves it as it is";

/// Who set `root`'s `java.configuration.maven.globalSettings`: Lenz (its file at `xml`), the user (another file), or
/// nobody (`None`).
pub fn maven_settings_owner(settings: &Settings, root: &Path, xml: &Path) -> Option<bool> {
    let (_, jdtls) = for_language(Language::Java)?;
    let options = settings.initialization(jdtls, Some(root));
    let named = options["settings"]["java"]["configuration"]["maven"]["globalSettings"].as_str()?;
    Some(Path::new(named) == xml)
}

fn prune(value: Option<&mut Value>) {
    let Some(Value::Object(map)) = value else { return };
    let keys: Vec<String> = map.keys().cloned().collect();
    for k in keys {
        prune(map.get_mut(&k));
        if map.get(&k).is_some_and(|v| v.as_object().is_some_and(serde_json::Map::is_empty)) { map.remove(&k); }
    }
}

/// Remove only this provider/workspace override; global and other projects' settings remain intact.
pub fn reset_project(file: &Path, provider: &str, root: &Path) -> Result<(), String> {
    let key = root.to_str().ok_or("Project path must be valid UTF-8")?;
    update_settings(file, provider, "project language server", |provider| {
        serde_json::from_value::<ProviderSettings>(Value::Object(provider.clone()))
            .map_err(|e| format!("Invalid provider settings: {e}"))?;
        if let Some(projects) = provider.get_mut("projects") {
            let projects = projects.as_object_mut().ok_or("projects must be an object")?;
            projects.remove(key);
            if projects.is_empty() { provider.remove("projects"); }
        }
        Ok(())
    })
}

/// What the user just chose about servers. Others may write the settings before it is written, so it is made again on
/// what the file holds then.
#[derive(Clone, Debug)]
pub enum Edit {
    /// `inner` keeps the answers for folders inside `folder`; else they are replaced.
    Trust { folder: PathBuf, trusted: bool, inner: bool },
    Enabled { provider: &'static str, browse: PathBuf, enabled: bool },
    Root { provider: &'static str, browse: PathBuf, root: Option<PathBuf> },
}

impl Edit {
    pub(super) fn apply(&self, settings: &mut Settings) {
        match self {
            Self::Trust { folder, trusted: false, inner: true } => settings.stay_restricted(folder.clone()),
            Self::Trust { folder, trusted, .. } => settings.set_trust(folder.clone(), *trusted),
            Self::Enabled { provider, browse, enabled } => {
                let disabled = &mut settings.providers.entry((*provider).into()).or_default().disabled;
                if *enabled { disabled.remove(browse); } else { disabled.insert(browse.clone()); }
            }
            Self::Root { provider, browse, root } => {
                let roots = &mut settings.providers.entry((*provider).into()).or_default().roots;
                match root { Some(root) => roots.insert(browse.clone(), root.clone()), None => roots.remove(browse) };
            }
        }
    }

    pub(crate) fn save(&self, file: &Path) -> Result<(), String> {
        change_settings(file, "language server", |object| {
            let mut settings: Settings = serde_json::from_value(Value::Object(object.clone())).map_err(|e| format!("Invalid provider settings: {e}"))?;
            self.apply(&mut settings);
            // shortcut: what only another version of Lenz knows is dropped, merge by key when there is such a field.
            if let Ok(Value::Object(new)) = serde_json::to_value(settings) { *object = new }
            Ok(())
        })
    }
}

/// Atomically change one provider while preserving unrelated and unknown settings.
pub(super) fn update_settings(
    file: &Path,
    provider_id: &str,
    label: &str,
    update: impl FnOnce(&mut serde_json::Map<String, Value>) -> Result<(), String>,
) -> Result<(), String> {
    change_settings(file, label, |settings| update(object_in(object_in(settings, "providers", "providers")?, provider_id, &format!("{provider_id} settings"))?))
}

/// Write what each of `edits` changes of the choices for a language in a folder: from the first to the second.
pub fn save_tools(file: &Path, edits: &[(PathBuf, &str, Tools, Tools)]) -> Result<(), String> {
    change_settings(file, "tool", |settings| {
        for (folder, language, was, now) in edits {
            let real = std::fs::canonicalize(folder);
            let folder = real.as_deref().unwrap_or(folder).to_str().ok_or("The project's folder must be valid UTF-8")?;
            let folders = object_in(settings, "tools", "tools")?;
            let languages = object_in(folders, folder, &format!("The tools of {folder}"))?;
            let tools = object_in(languages, language, &format!("The {language} tools of {folder}"))?;
            if now.environment != was.environment {
                let chosen = match &now.environment {
                    Some(Chosen::At(path)) => Some(path.to_str().ok_or("The chosen path must be valid UTF-8")?),
                    Some(Chosen::Automatic) => Some(AUTOMATIC),
                    None => None,
                };
                set(tools, "environment", chosen);
            }
            if now.runner != was.runner { set(tools, "runner", now.runner.as_deref()) }
            if now.starts_with != was.starts_with {
                let all = object_in(tools, "starts_with", "starts_with")?;
                let ids = was.starts_with.keys().chain(now.starts_with.keys());
                for id in ids.filter(|id| was.starts_with.get(*id) != now.starts_with.get(*id)) { set(all, id, now.starts_with.get(id).map(String::as_str)) }
                if all.is_empty() { tools.remove("starts_with"); }
            }
            // Nothing is left behind where nothing is chosen.
            if tools.is_empty() { languages.remove(*language); }
            if languages.is_empty() { folders.remove(folder); }
            if folders.is_empty() { settings.remove("tools"); }
        }
        Ok(())
    })
}

/// Write which debugger is the one of `entry`, in place of `was`. The path of another one does not stay.
pub fn save_debugger(file: &Path, entry: &str, name: Option<&str>, another: bool) -> Result<(), String> {
    change_settings(file, "debugger", |settings| {
        let providers = object_in(settings, "providers", "providers")?;
        let own = object_in(providers, entry, &format!("{entry} settings"))?;
        set(own, "debugger_name", name);
        if another { own.remove("debugger"); }
        if own.is_empty() { providers.remove(entry); }
        if providers.is_empty() { settings.remove("providers"); }
        Ok(())
    })
}

/// Set `key` of `object` to `text`, or take it away.
fn set(object: &mut serde_json::Map<String, Value>, key: &str, text: Option<&str>) {
    match text { Some(text) => { object.insert(key.into(), json!(text)); } None => { object.remove(key); } }
}

/// The object `key` of `parent`, made when it is missing; `what` it is, for the error.
fn object_in<'a>(parent: &'a mut serde_json::Map<String, Value>, key: &str, what: &str) -> Result<&'a mut serde_json::Map<String, Value>, String> {
    parent.entry(key).or_insert_with(|| json!({})).as_object_mut().ok_or_else(|| format!("{what} must be a JSON object"))
}

/// Change the settings in `file`, all else in it left as it is; what `update` refuses, or another program changed
/// meanwhile, is not written.
fn change_settings(file: &Path, label: &str, update: impl FnOnce(&mut serde_json::Map<String, Value>) -> Result<(), String>) -> Result<(), String> {
    /// Two changes in this process wait for each other; one in another process is noticed before the rename.
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let original = match std::fs::symlink_metadata(file) {
        Ok(_) => Some(
            lenz_content::theme::read_bounded(file)
                .map_err(|e| format!("Cannot read provider settings: {e}"))?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read provider settings: {e}")),
    };
    let mut value: Value = original
        .as_deref()
        .map(serde_json::from_slice)
        .transpose()
        .map_err(|e| format!("Provider settings contain invalid JSON: {e}"))?
        .unwrap_or_else(|| json!({}));
    let object = value
        .as_object_mut()
        .ok_or("Provider settings must be a JSON object")?;
    update(object)?;
    let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    if bytes.len() > 65536 {
        return Err("Provider settings exceed 64 KiB".into());
    }
    let parent = file
        .parent()
        .ok_or("Provider settings have no parent folder")?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Cannot create provider settings folder: {e}"))?;
    write_private(file, &bytes, || {
        if lenz_content::theme::read_bounded(file).ok() != original {
            return Err(std::io::Error::other(
                "Provider settings changed; try again",
            ));
        }
        Ok(())
    })
    .map_err(|e| format!("Could not save {label} settings: {e}"))
}

/// Replace `file` with `bytes` atomically, through a temporary file created private (0600: providers' `env` may hold
/// secrets) that keeps an existing file's permissions; `check` runs right before the rename, and its error leaves
/// `file` as it was.
pub(crate) fn write_private(file: &Path, bytes: &[u8], check: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = file.with_extension(format!(
        "runtime-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let result = (|| {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut output = options.open(&temp)?;
        if let Ok(metadata) = std::fs::metadata(file) {
            output.set_permissions(metadata.permissions())?;
        }
        output.write_all(bytes)?;
        check()?;
        std::fs::rename(&temp, file)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooling_defaults_can_be_disabled_without_resetting_project_settings() {
        let d = tempfile::tempdir().unwrap(); let root = d.path(); let file = root.join("providers.json");
        assert!(Settings::default().ruby_tooling_excluded(root));
        std::fs::write(&file, json!({"providers":{"ruby-lsp":{"projects":{root.to_str().unwrap():{"keep":true,"indexing":{"excludedPatterns":["generated/**/*.rb"]}}}}}}).to_string()).unwrap();
        set_ruby_tooling_excluded(&file, root, false).unwrap();
        let settings = Settings::read(&file);
        assert!(!settings.ruby_tooling_excluded(root));
        let (_, ruby) = for_language(Language::Ruby).unwrap();
        let opts = settings.initialization(ruby, Some(root));
        assert_eq!(opts["keep"], true);
        assert_eq!(opts["indexing"]["excludedGems"], json!([]));
        assert_eq!(opts["indexing"]["excludedPatterns"], json!(["generated/**/*.rb"]));
        set_ruby_tooling_excluded(&file, root, true).unwrap();
        assert!(Settings::read(&file).ruby_tooling_excluded(root));
    }

    #[test]
    fn ruby_project_exclusions_preserve_user_settings_and_reset_only_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("rails");
        std::fs::create_dir(&root).unwrap();
        let file = dir.path().join("providers.json");
        let original = json!({"future":true,"providers":{"ruby-lsp":{
            "env":{"KEEP":"yes"},"future":42,
            "settings":{"indexing":{"excludedGems":["global-tool"],"includedGems":["parser","keep-me"]}},
            "projects":{root.to_str().unwrap():{"keep":true,"indexing":{"excludedGems":["local-tool"],"excludedPatterns":["generated/**/*.rb"]}},"/other":{"keep":"other"}}
        },"pyright":{"settings":{"keep":true}}}});
        std::fs::write(&file, original.to_string()).unwrap();
        exclude_ruby_tooling(&file, &root).unwrap();
        let value: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(value["future"], true);
        assert_eq!(value["providers"]["ruby-lsp"]["future"], 42);
        assert_eq!(value["providers"]["ruby-lsp"]["settings"], original["providers"]["ruby-lsp"]["settings"]);
        let project = &value["providers"]["ruby-lsp"]["projects"][root.to_str().unwrap()];
        assert_eq!(project["keep"], true);
        assert_eq!(project["indexing"]["excludedPatterns"], json!(["generated/**/*.rb"]));
        assert!(project["indexing"]["excludedGems"].as_array().unwrap().contains(&json!("local-tool")));
        assert_eq!(project["indexing"]["includedGems"], json!(["keep-me"]));
        let s = Settings::read(&file);
        assert!(s.ruby_tooling_excluded(&root));
        assert!(!s.ruby_tooling_excluded(Path::new("/other")));
        assert_eq!(s.initialization(for_language(Language::Ruby).unwrap().1, Some(Path::new("/other")))["indexing"]["excludedGems"], json!(["global-tool"]));
        reset_project(&file, "ruby-lsp", &root).unwrap();
        let mut expected = original;
        expected["providers"]["ruby-lsp"]["projects"].as_object_mut().unwrap().remove(root.to_str().unwrap());
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(), expected);
    }

    #[test]
    fn ruby_project_exclusions_refuse_malformed_or_legacy_configuration_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("providers.json");
        for bytes in ["{bad", r#"{"providers":{"ruby-lsp":{"projects":[]}}}"#,
            r#"{"providers":{"ruby-lsp":{"settings":{"indexing":{"excludedGems":"bad"}}}}}"#,
            r#"{"providers":{"ruby-lsp":{"settings":{"indexing":{"includedGems":[1]}}}}}"#] {
            std::fs::write(&file, bytes).unwrap();
            assert!(exclude_ruby_tooling(&file, dir.path()).is_err(), "{bytes}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bytes);
        }
        std::fs::write(&file, "{}").unwrap();
        std::fs::write(dir.path().join(".index.yml"), "excluded_gems: []\n").unwrap();
        assert!(exclude_ruby_tooling(&file, dir.path()).unwrap_err().contains(".index.yml"));
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{}");
    }

    #[test]
    fn pyright_node_override_selects_matching_server_and_preserves_custom_launch() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("Node with spaces/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("node"), "").unwrap();
        std::fs::write(bin.join("pyright-langserver"), "").unwrap();
        let pyright = for_language(Language::Python).unwrap().1;
        let mut s: Settings = serde_json::from_value(json!({"providers":{"pyright":{
            "node":bin.join("node"),"args":["--stdio","--custom"],
            "env":{"PATH":"/custom/bin","KEEP":"yes"}
        }}})).unwrap();
        let launch = s.launch(pyright);
        assert_eq!(launch.executable, bin.join("pyright-langserver"));
        assert_eq!(launch.args, ["--stdio", "--custom"]);
        assert!(launch.env.contains(&("KEEP".into(), "yes".into())));
        assert_eq!(std::env::split_paths(launch.path().unwrap()).collect::<Vec<_>>(), [bin.clone(), PathBuf::from("/custom/bin")]);
        s.providers.get_mut("pyright").unwrap().executable = Some("/custom/pyright".into());
        assert_eq!(s.launch(pyright).executable, PathBuf::from("/custom/pyright"));
        let ra = &PROVIDERS[0];
        s.providers.entry(ra.id.into()).or_default().env.insert("PATH".into(), "/ra/bin".into());
        s.providers.get_mut(ra.id).unwrap().node = Some(bin.join("node"));
        assert_eq!(s.launch(ra).path(), Some(std::ffi::OsStr::new("/ra/bin")));
    }

    #[test]
    fn bash_language_server_is_answered_without_the_tools_lenz_runs_and_never_asked_to_fix_or_format() {
        let (_, bash) = for_language(Language::Bash).unwrap();
        assert_eq!(bash.id, "bash-language-server");
        let mut settings = Settings::default();
        settings.providers.insert(bash.id.into(), ProviderSettings { settings: Some(json!({ "shell": "sh", "shellcheckPath": "/opt/shellcheck", "shfmt": { "path": "/opt/shfmt", "caseIndent": true } })), ..Default::default() });
        // Lenz reads the user's settings as they are; the server is answered without the tools or Lenz's `shell` key.
        assert_eq!(settings.initialization(bash, None)["shellcheckPath"], "/opt/shellcheck");
        let answered = settings.configuration(bash, None, Some("bashIde"));
        assert_eq!(answered, json!({ "explainshellEndpoint": "", "shellcheckPath": "", "shfmt": { "path": "", "caseIndent": true } }));
        assert_eq!(settings.configuration(bash, None, Some("bashIde.shfmt.path")), json!(""));
        assert_eq!((bash.withheld)(settings.initialization(bash, None)), answered, "initializationOptions are withheld alike");
        assert_eq!(bash.ignores, ["codeActionProvider", "documentFormattingProvider"]);
    }

    #[test]
    fn go_roots_prefer_a_go_work_above_the_module() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let write = |p: &str| { std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap(); std::fs::write(w.join(p), "").unwrap(); };
        write("svc/go.mod");
        write("svc/cmd/main.go");
        write("lone.go");
        assert_eq!(go_root(&w.join("svc/cmd/main.go"), Some(w)), Some(w.join("svc")));
        write("go.work");
        assert_eq!(go_root(&w.join("svc/cmd/main.go"), Some(w)), Some(w.to_owned()), "a go.work above the module is the workspace");
        // Never above the opened folder, nor (with none open) above the file's own folder.
        assert_eq!(go_root(&w.join("svc/cmd/main.go"), Some(&w.join("svc"))), Some(w.join("svc")), "a go.work above the opened folder is not");
        assert_eq!(go_root(&w.join("svc/cmd/main.go"), None), None);
        assert_eq!(go_root(&w.join("svc/go.mod"), None), Some(w.join("svc")));
        let d2 = tempfile::tempdir().unwrap();
        std::fs::write(d2.path().join("lone.go"), "").unwrap();
        assert_eq!(go_root(&d2.path().join("lone.go"), Some(d2.path())), None);
    }

    #[test]
    fn rust_roots_follow_cargo_workspaces_and_rust_project_json() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let write = |p: &str, s: &str| {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), s).unwrap();
        };
        write("Cargo.toml", "[workspace]\nmembers = [\"a\", \"crates/*\"]\nexclude = [\"crates/skip\"]\n");
        write("a/Cargo.toml", "[package]\nname = \"a\"\n");
        write("a/src/lib.rs", "");
        write("crates/b/Cargo.toml", "[package]\nname = \"b\"\n");
        write("crates/b/src/lib.rs", "");
        write("crates/skip/Cargo.toml", "[package]\nname = \"skip\"\n");
        write("crates/skip/src/lib.rs", "");
        write("solo/Cargo.toml", "[package]\nname = \"solo\"\n");
        write("solo/src/main.rs", "");
        write("far/inner/Cargo.toml", "[package]\nname = \"inner\"\nworkspace = \"../..\"\n");
        write("far/inner/src/lib.rs", "");
        write("custom/rust-project.json", "{}");
        write("custom/src/x.rs", "");
        write("loose/x.rs", "");
        let root = |p: &str| rust_root(&w.join(p), Some(w));
        assert_eq!(root("a/src/lib.rs").as_deref(), Some(w));
        assert_eq!(root("crates/b/src/lib.rs").as_deref(), Some(w), "a glob member");
        assert_eq!(root("crates/skip/src/lib.rs").as_deref(), Some(&*w.join("crates/skip")), "excluded");
        assert_eq!(root("solo/src/main.rs").as_deref(), Some(&*w.join("solo")), "not a member: its own root");
        assert_eq!(root("far/inner/src/lib.rs").as_deref(), Some(w), "package.workspace");
        assert_eq!(root("Cargo.toml").as_deref(), Some(w));
        assert_eq!(root("custom/src/x.rs").as_deref(), Some(&*w.join("custom")));
        // Never above the opened folder: a workspace above it, or one `package.workspace` names there, is not the
        // project's; with no folder open, nothing above the file's own folder.
        assert_eq!(rust_root(&w.join("a/src/lib.rs"), Some(&w.join("a"))).as_deref(), Some(&*w.join("a")));
        assert_eq!(rust_root(&w.join("far/inner/src/lib.rs"), Some(&w.join("far"))).as_deref(), Some(&*w.join("far/inner")), "package.workspace above it");
        write("far/inner/escape/Cargo.toml", "[package]\nname = \"escape\"\nworkspace = \"/\"\n");
        assert_eq!(rust_root(&w.join("far/inner/escape/Cargo.toml"), Some(w)).as_deref(), Some(&*w.join("far/inner/escape")), "an absolute workspace outside it");
        assert_eq!(rust_root(&w.join("a/src/lib.rs"), None), None);
        assert_eq!(rust_root(&w.join("a/Cargo.toml"), None).as_deref(), Some(&*w.join("a")));
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("x.rs"), "").unwrap();
        assert_eq!(rust_root(&other.path().join("x.rs"), Some(other.path())), None);
    }

    #[test]
    fn typescript_roots_share_one_server_per_browsing_root_and_name_jsx_and_tsx() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        for p in ["web/package.json", "web/tsconfig.json", "web/src/a.ts", "web/packages/ui/tsconfig.json", "web/packages/ui/b.tsx", "loose/c.js"] {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), "").unwrap();
        }
        assert_eq!(typescript_root(&w.join("web/packages/ui/b.tsx"), Some(w), None).as_deref(), Some(&*w.join("web")), "nested configurations share the outer server");
        assert_eq!(typescript_root(&w.join("loose/c.js"), Some(w), None).as_deref(), Some(w), "no project: the browsing root");
        assert_eq!(typescript_root(&w.join("web/packages/ui/b.tsx"), None, None).as_deref(), Some(&*w.join("web/packages/ui")), "without a browsing root: the nearest");
        let ts = &PROVIDERS[2];
        assert_eq!((ts.language_id)(Language::Tsx, Path::new("a.tsx")), "typescriptreact");
        assert_eq!((ts.language_id)(Language::JavaScript, Path::new("a.jsx")), "javascriptreact");
        assert_eq!((ts.language_id)(Language::JavaScript, Path::new("A.JSX")), "javascriptreact");
        std::fs::create_dir_all(w.join("web/node_modules/@types/x")).unwrap();
        assert_eq!(typescript_root(&w.join("web/node_modules/@types/x/index.d.ts"), None, None).as_deref(), Some(&*w.join("web/node_modules/@types/x")), "a lone dependency: never above its own folder");
        assert_eq!(typescript_root(&w.join("web/node_modules/@types/x/index.d.ts"), None, Some(w)).as_deref(), Some(&*w.join("web")), "a dependency joins its project's server, inside the trusted folder holding it");
        assert_eq!(typescript_root(&w.join("web/node_modules/@types/x/index.d.ts"), None, Some(&w.join("web/node_modules"))).as_deref(), Some(&*w.join("web/node_modules/@types/x")));
        assert_eq!(typescript_root(&w.join("web/node_modules/@types/x/index.d.ts"), Some(w), None).as_deref(), Some(&*w.join("web")));
        assert_eq!((ts.language_id)(Language::JavaScript, Path::new("a.mjs")), "javascript");
        assert_eq!(for_language(Language::Tsx).map(|(_, p)| p.id), Some("typescript-language-server"));
        assert_eq!(origin(Path::new("/p/node_modules/@types/node/fs.d.ts"), Some(Language::TypeScript)), "a type declaration package");
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    /// Which TypeScript server serves a workspace: typescript-language-server wherever it finds a TypeScript with
    /// tsserver (the project's, else its own), typescript-go (`tsc --lsp`) where only TypeScript 7 is there.
    #[test]
    fn typescript_7_projects_and_installations_are_served_by_typescript_go() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let write = |p: &str, s: &str| {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), s).unwrap();
        };
        let package = |dir: &str, version: &str| write(&format!("{dir}/package.json"), &format!("{{ \"name\": \"typescript\", \"version\": \"{version}\" }}"));
        let link = |from: &str, to: &str| {
            std::fs::create_dir_all(w.join(from).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(w.join(to), w.join(from)).unwrap();
        };
        // An installation: typescript-language-server with TypeScript 7 beside it (no tsserver), `tsc` 7 on PATH.
        write("g/lib/node_modules/typescript-language-server/lib/cli.mjs", "");
        link("g/bin/typescript-language-server", "g/lib/node_modules/typescript-language-server/lib/cli.mjs");
        package("g/lib/node_modules/typescript", "7.0.2");
        write("g/lib/node_modules/typescript/bin/tsc", "");
        link("g/bin/tsc", "g/lib/node_modules/typescript/bin/tsc");
        // Projects: TypeScript 5 (with tsserver), TypeScript 7 (its own tsc), none.
        package("ts5/node_modules/typescript", "5.8.3");
        write("ts5/node_modules/typescript/lib/tsserver.js", "");
        package("ts7/node_modules/typescript", "7.0.2");
        write("ts7/node_modules/typescript/bin/tsc", "");
        link("ts7/node_modules/.bin/tsc", "ts7/node_modules/typescript/bin/tsc");
        std::fs::create_dir_all(w.join("plain/src")).unwrap();
        let path = w.join("g/bin").display().to_string();
        let settings = |extra: serde_json::Value| -> Settings {
            let mut all = serde_json::json!({ "typescript-language-server": { "env": { "PATH": path } }, "typescript-go": { "env": { "PATH": path } } });
            for (id, v) in extra.as_object().into_iter().flatten() {
                all[id].as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
            }
            serde_json::from_value(serde_json::json!({ "providers": all })).unwrap()
        };
        let (tls, _) = for_language(Language::TypeScript).unwrap();
        let go = PROVIDERS.iter().position(|p| p.id == "typescript-go").unwrap();
        // `w` opened, not trusted: nothing of the project's runs.
        let serving = |root: &str, s: &Settings| PROVIDERS[serving(tls, &w.join(root), s, Some(w), None)].id;
        let s = settings(serde_json::json!({}));
        // `w` opened and trusted: its projects' own tsc may run.
        let go_in = |root: &str, s: &Settings| go_executable(&w.join(root), &s.launch_in(&PROVIDERS[go], &w.join(root), Some(w)));
        assert_eq!(serving("ts5", &s), "typescript-language-server", "the project's TypeScript has tsserver");
        assert_eq!(serving("ts7/src", &s), "typescript-go", "a TypeScript 7 project (from a folder inside it)");
        assert_eq!(serving("plain", &s), "typescript-go", "no project TypeScript, and the installed one is TypeScript 7");
        write("ts5copy/lib/tsserver.js", "");
        let configured = settings(serde_json::json!({ "typescript-language-server": { "settings": { "tsserver": { "path": w.join("ts5copy/lib/tsserver.js") } } } }));
        assert_eq!(serving("plain", &configured), "typescript-language-server", "a tsserver named in its settings");
        let gone = settings(serde_json::json!({ "typescript-language-server": { "settings": { "tsserver": { "path": "/nonexistent/tsserver.js" } } } }));
        assert_eq!(serving("plain", &gone), "typescript-go", "a named tsserver that is not there is ignored, as it does");
        assert_eq!(go_in("ts7", &s), Ok(w.join("ts7/node_modules/.bin/tsc")), "a trusted project's own tsc first");
        assert_eq!(go_executable(&w.join("ts7"), &s.launch(&PROVIDERS[go])), Ok(w.join("g/bin/tsc")), "an untrusted project's tsc never runs");
        let elsewhere = s.launch_in(&PROVIDERS[go], w, None);
        assert_eq!(go_executable(&w.join("ts7"), &elsewhere), Ok(w.join("g/bin/tsc")), "a workspace in no trusted folder is not trusted");
        assert_eq!(go_executable(&w.join("plain"), &s.launch(&PROVIDERS[go])), Ok(w.join("g/bin/tsc")));
        assert_eq!(go_in("plain", &s), Ok(w.join("g/bin/tsc")));
        // typescript-language-server with a TypeScript of its own that has tsserver: it serves projects without one.
        write("g/lib/node_modules/typescript/lib/tsserver.js", "");
        assert_eq!(serving("plain", &s), "typescript-language-server");
        assert_eq!(serving("ts7", &s), "typescript-go", "the project's TypeScript decides");
        std::fs::remove_file(w.join("g/lib/node_modules/typescript/lib/tsserver.js")).unwrap();
        // No TypeScript 7 to run: typescript-language-server, which says what is missing.
        package("g/lib/node_modules/typescript", "5.8.3");
        assert!(go_executable(&w.join("plain"), &s.launch(&PROVIDERS[go])).is_err(), "`tsc` 5 has no --lsp");
        assert_eq!(serving("plain", &s), "typescript-language-server");
        assert_eq!(go_in("ts7", &s), Ok(w.join("ts7/node_modules/.bin/tsc")), "the trusted project's own tsc 7 still runs");
        // Untrusted, it still decides the server, which then says it does not run it and how to trust the folder.
        assert_eq!(serving("ts7", &s), "typescript-go");
        let why = go_executable(&w.join("ts7"), &s.launch(&PROVIDERS[go])).unwrap_err();
        assert!(why.contains("ts7/node_modules/.bin/tsc") && why.contains("Trust Project Tools in This Folder"), "{why}");
        let notice = go_tools(&w.join("ts7"), &Value::Null, None, None).unwrap();
        assert!(notice.contains("is not run, because this folder is not trusted"), "{notice}");
        assert_eq!(go_tools(&w.join("ts7"), &Value::Null, None, Some(w)), Ok(String::new()));
        // A tsc above the trusted folder (or above the workspace with none) is never searched for.
        assert!(go_executable(&w.join("ts7/sub"), &s.launch_in(&PROVIDERS[go], &w.join("ts7/sub"), Some(&w.join("ts7/sub")))).is_err());
        // The TypeScript decision does not look above the opened folder either.
        assert_eq!(PROVIDERS[super::serving(tls, &w.join("ts7/src"), &s, Some(&w.join("ts7/src")), None)].id, "typescript-language-server", "a TypeScript 7 above the opened folder is not the project's");
        package("g/lib/node_modules/typescript", "7.0.2");
        let nowhere = settings(serde_json::json!({ "typescript-go": { "executable": "/nonexistent/tsc" } }));
        assert_eq!(serving("ts7", &nowhere), "typescript-language-server", "the named executable is not there");
        // typescript-language-server not installed: typescript-go where it can run.
        let missing = settings(serde_json::json!({ "typescript-language-server": { "executable": "/nonexistent/tls" } }));
        assert_eq!(serving("plain", &missing), "typescript-go");
        // Other languages have one provider.
        assert_eq!(super::serving(0, w, &Settings::default(), None, None), 0, "rust-analyzer");
    }

    #[test]
    fn a_choice_counts_in_the_nearest_folder_at_or_above() {
        let s: Settings = serde_json::from_value(json!({ "tools": {
            "/p": { "javascript": { "environment": "/n/24" } },
            "/p/web": { "javascript": { "environment": "automatic" } },
            "/p/web/api": { "python": { "environment": ".venv" }, "javascript": { "runner": "vitest" } },
        } })).unwrap();
        let at = |language: &str, dir: &str| s.environment(language, Path::new(dir)).map(|(folder, chosen)| (folder.to_str().unwrap().to_owned(), chosen));
        assert_eq!(at("javascript", "/p"), Some(("/p".into(), Chosen::At("/n/24".into()))));
        assert_eq!(at("javascript", "/p/x"), Some(("/p".into(), Chosen::At("/n/24".into()))));
        assert_eq!(at("javascript", "/p/web/api"), Some(("/p/web".into(), Chosen::Automatic)), "another choice of that folder is none of an environment");
        assert_eq!(at("python", "/p/web/api/x"), Some(("/p/web/api".into(), Chosen::At("/p/web/api/.venv".into()))), "written by hand, from its folder");
        assert_eq!(at("ruby", "/p/web"), None);
        assert_eq!(at("javascript", "/pq"), None);
    }

    /// The choice of an environment alone.
    fn on(path: &str) -> Tools { Tools { environment: Some(Chosen::At(path.into())), ..Tools::default() } }

    #[test]
    fn a_runner_and_its_beginning_count_in_the_nearest_folder_that_has_each() {
        let s: Settings = serde_json::from_value(json!({ "tools": {
            "/p": { "javascript": { "runner": "vitest", "starts_with": { "vitest": "pnpm vitest", "jest": "" } } },
            "/p/web": { "javascript": { "runner": "automatic", "environment": "/n/24" } },
            "/p/web/a": { "javascript": { "starts_with": { "jest": "npx jest" } } },
        } })).unwrap();
        let p = Path::new;
        assert_eq!(s.runner("javascript", p("/p/x")), Some((p("/p"), "vitest")));
        assert_eq!(s.runner("javascript", p("/p/web/a")), Some((p("/p/web"), "automatic")));
        assert_eq!(s.runner("python", p("/p")), None);
        assert_eq!(s.starts_with("javascript", "vitest", p("/p/web/a")), Some((p("/p"), "pnpm vitest")));
        assert_eq!(s.starts_with("javascript", "jest", p("/p/web/a/x")), Some((p("/p/web/a"), "npx jest")));
        assert_eq!(s.starts_with("javascript", "jest", p("/p")), None, "an empty one is none");
        // What a folder has itself.
        let own = |dir: &str| s.own_tools("javascript", p(dir));
        assert_eq!(own("/p"), Tools { environment: None, runner: Some("vitest".into()), starts_with: [("vitest".into(), "pnpm vitest".into())].into() });
        assert_eq!(own("/p/web"), Tools { runner: Some("automatic".into()), ..on("/n/24") });
        assert_eq!(own("/p/web/b"), Tools::default());
    }

    #[test]
    fn saving_one_choice_leaves_the_others_and_what_is_unknown() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        let now = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["tools"].clone();
        std::fs::write(&file, json!({ "tools": { "/p": { "rust": { "runner": "nextest", "starts_with": { "nextest": "cargo nextest run", "cargo-test": "cross test" }, "later": 1 } } } }).to_string()).unwrap();
        let was = Settings::read(&file).own_tools("rust", Path::new("/p"));
        save_tools(&file, &[("/p".into(), "rust", was.clone(), Tools { environment: Some(Chosen::Automatic), ..was.clone() })]).unwrap();
        assert_eq!(now(), json!({ "/p": { "rust": { "environment": "automatic", "runner": "nextest", "starts_with": { "nextest": "cargo nextest run", "cargo-test": "cross test" }, "later": 1 } } }));
        // Only what differs is written: a runner of this Lenz, one beginning changed and one taken away.
        let was = Settings::read(&file).own_tools("rust", Path::new("/p"));
        save_tools(&file, &[("/p".into(), "rust", was, Tools { runner: Some("cargo-test".into()), starts_with: [("cargo-test".into(), "cargo +nightly test".into())].into(), ..Tools::default() })]).unwrap();
        assert_eq!(now(), json!({ "/p": { "rust": { "runner": "cargo-test", "starts_with": { "cargo-test": "cargo +nightly test" }, "later": 1 } } }));
        let was = Settings::read(&file).own_tools("rust", Path::new("/p"));
        save_tools(&file, &[("/p".into(), "rust", was, Tools::default())]).unwrap();
        assert_eq!(now(), json!({ "/p": { "rust": { "later": 1 } } }));
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn a_choice_holds_behind_a_link_and_for_an_inner_folder_opened_alone() {
        let d = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(d.path()).unwrap().join("shop");
        std::fs::create_dir_all(real.join("web")).unwrap();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let file = d.path().join("providers.json");
        save_tools(&file, &[(link.clone(), "go", Tools::default(), on("/g/1.26.0"))]).unwrap();
        let s = Settings::read(&file);
        assert_eq!(s.tools.as_object().unwrap().keys().collect::<Vec<_>>(), [real.to_str().unwrap()]);
        for dir in [real.clone(), link.clone(), link.join("web"), real.join("web")] {
            assert_eq!(s.environment("go", &dir), Some((real.as_path(), Chosen::At("/g/1.26.0".into()))), "{}", dir.display());
        }
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn saving_a_choice_keeps_everything_else_in_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        let mut all = json!({ "future": 1, "trusted": ["/w"], "providers": { "gopls": { "args": ["serve"], "later": true } },
            "tools": { "/p": { "go": { "environment": "/g/1", "runner": "gotestsum" }, "ruby": { "environment": "/r/3" } }, "/q": { "go": { "environment": "/g/2" } } } });
        std::fs::write(&file, all.to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        let now = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
        save_tools(&file, &[("/p".into(), "go", on("/g/1"), Tools { environment: Some(Chosen::Automatic), ..Tools::default() }), ("/n".into(), "python", Tools::default(), on("/v"))]).unwrap();
        all["tools"]["/p"]["go"]["environment"] = json!("automatic");
        all["tools"]["/n"] = json!({ "python": { "environment": "/v" } });
        assert_eq!(now(), all);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        save_tools(&file, &[("/p".into(), "go", on("/g/1"), Tools::default()), ("/p".into(), "ruby", on("/r/3"), Tools::default()), ("/n".into(), "python", on("/v"), Tools::default())]).unwrap();
        assert_eq!(now()["tools"], json!({ "/p": { "go": { "runner": "gotestsum" } }, "/q": { "go": { "environment": "/g/2" } } }));
    }

    #[test]
    fn taking_the_last_choice_away_leaves_no_empty_entries() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("lenz-code/providers.json");
        save_tools(&file, &[("/p".into(), "go", Tools::default(), on("/g/1"))]).unwrap();
        save_tools(&file, &[("/p".into(), "go", on("/g/1"), Tools::default()), ("/p".into(), "rust", on("/r"), Tools::default())]).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(), json!({}));
    }

    #[test]
    fn choices_that_cannot_be_saved_change_nothing() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        for text in ["{", "[]", r#"{"tools":[]}"#, r#"{"tools":{"/p":[]}}"#, r#"{"tools":{"/p":{"go":1}}}"#] {
            std::fs::write(&file, text).unwrap();
            assert!(save_tools(&file, &[("/p".into(), "go", Tools::default(), on("/g/1"))]).is_err(), "{text}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn an_answer_about_trust_keeps_the_choices() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        let tools = json!({ "/p": { "go": { "environment": "/g/1", "starts_with": { "go-test": "gotestsum --" } } } });
        std::fs::write(&file, json!({ "tools": tools }).to_string()).unwrap();
        let mut s = Settings::read(&file);
        s.set_trust("/p".into(), true);
        assert!(s.save(&file));
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["tools"], tools);
        assert!(Settings::default().save(&file));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("tools"), "nothing is written where nothing was chosen");
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn saved_settings_stay_private_and_keep_trusted_folders() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("lenz-code/providers.json");
        let mode = || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        let mut s = Settings::default();
        s.trusted.insert(d.path().join("proj"));
        s.providers.entry("other".into()).or_default().env.insert("SECRET".into(), "dummy".into());
        assert!(s.save(&file));
        assert_eq!(mode(), 0o600, "a new file is private");
        assert_eq!(Settings::read(&file), s, "trusted folders and env are kept");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(Settings::default().save(&file));
        assert_eq!(mode(), 0o640, "an existing file keeps its permissions");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(s.save(&file));
        assert_eq!(mode(), 0o600);
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
        let proj = d.path().join("proj");
        assert_eq!(s.trust(&proj), Trust::Trusted);
        assert_eq!(s.trust(&proj.join("src/deep")), Trust::Trusted, "a folder inside a trusted one is trusted");
        assert_eq!(s.trust(d.path()), Trust::Unasked, "a folder holding a trusted one is not trusted");
        // A declined folder is remembered as such, inside a trusted one too: the nearest decision wins.
        s.set_trust(proj.join("vendor"), false);
        assert_eq!(s.trust(&proj.join("vendor/x")), Trust::Declined);
        assert_eq!(s.trust(&proj.join("src")), Trust::Trusted);
        assert_eq!(s.trusted_folder(&proj.join("src")), Some(proj.as_path()));
        assert_eq!(s.trusted_folder(&proj.join("vendor")), None);
        s.set_trust(proj.join("vendor"), true);
        assert!(s.declined.is_empty() && s.trusted.contains(&proj.join("vendor")), "a folder is in one set at most");
        s.set_trust(proj.clone(), false);
        assert_eq!(s.trust(&proj.join("src")), Trust::Declined);
        // Saved and read again (a restart): the declined folders stay declined, privately.
        assert!(s.save(&file));
        assert_eq!(mode(), 0o600);
        assert_eq!(Settings::read(&file), s, "declined folders are kept");
        assert_eq!(Settings::read(&file).trust(&proj), Trust::Declined);
        // A file written before declined folders existed still loads.
        std::fs::write(&file, r#"{ "providers": {}, "trusted": ["/w"] }"#).unwrap();
        assert_eq!(Settings::read(&file).trust(Path::new("/w/x")), Trust::Trusted);
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn java_roots_follow_builds_and_workspace_data_is_per_project_and_launch() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        for p in ["app/pom.xml", "app/core/pom.xml", "app/core/src/main/java/A.java", "plain/src/B.java", "gr/settings.gradle", "gr/lib/build.gradle", "gr/lib/src/C.java"] {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), "").unwrap();
        }
        assert_eq!(java_root(&w.join("app/core/src/main/java/A.java"), Some(w), None).as_deref(), Some(&*w.join("app")), "the outermost build");
        assert_eq!(java_root(&w.join("app/core/src/main/java/A.java"), None, Some(w)).as_deref(), Some(&*w.join("app")), "up through parent builds");
        assert_eq!(java_root(&w.join("gr/lib/src/C.java"), None, Some(w)).as_deref(), Some(&*w.join("gr")), "a Gradle settings file above");
        assert_eq!(java_root(&w.join("plain/src/B.java"), Some(w), None).as_deref(), Some(w), "no build: the browsing root");
        assert_eq!(java_root(&w.join("plain/src/B.java"), None, Some(w)).as_deref(), Some(&*w.join("plain/src")), "no build, no browsing root");
        assert_eq!(java_root(&w.join("app/core/src/main/java/A.java"), None, None).as_deref(), Some(&*w.join("app/core/src/main/java")), "no higher than the file's own folder with no folder open or trusted");
        // Without a browsing root, never above a folder every account can write to (`/tmp`): a build there may be
        // anyone's. Its subfolders keep their own builds.
        use std::os::unix::fs::PermissionsExt;
        for p in ["shared/build.gradle", "shared/notes/N.java", "shared/proj/settings.gradle", "shared/proj/src/M.java"] {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), "").unwrap();
        }
        std::fs::set_permissions(w.join("shared"), std::fs::Permissions::from_mode(0o1777)).unwrap();
        assert_eq!(java_root(&w.join("shared/notes/N.java"), None, Some(w)).as_deref(), Some(&*w.join("shared/notes")), "a build in a shared folder above");
        std::fs::rename(w.join("shared/build.gradle"), w.join("shared/pom.xml")).unwrap();
        assert_eq!(java_root(&w.join("shared/proj/src/M.java"), None, Some(w)).as_deref(), Some(&*w.join("shared/proj")), "a parent build in a shared folder");
        assert_eq!(java_root(&w.join("shared/proj/src/M.java"), Some(w), None).as_deref(), Some(&*w.join("shared")), "an opened folder still decides");
        std::fs::set_permissions(w.join("shared"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(java_root(&w.join("shared/proj/src/M.java"), None, Some(w)).as_deref(), Some(&*w.join("shared")), "the user's own parent build");
        // A build file that is not the user's own, or that others can write to, is not adopted either.
        std::fs::set_permissions(w.join("shared/pom.xml"), std::fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(java_root(&w.join("shared/proj/src/M.java"), None, Some(w)).as_deref(), Some(&*w.join("shared/proj")), "a build others can write to");
        std::fs::set_permissions(w.join("shared/pom.xml"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(owned_by(&w.join("shared/pom.xml"), owner_of(w)) && !owned_by(&w.join("shared/pom.xml"), owner_of(w).map(|u| u + 1)));
        // The user's own link to a build file counts as theirs.
        std::fs::create_dir(w.join("keep")).unwrap();
        std::fs::rename(w.join("shared/pom.xml"), w.join("keep/pom.xml")).unwrap();
        std::os::unix::fs::symlink(w.join("keep/pom.xml"), w.join("shared/pom.xml")).unwrap();
        assert_eq!(java_root(&w.join("shared/proj/src/M.java"), None, Some(w)).as_deref(), Some(&*w.join("shared")), "the user's own link");
        let l = Launch { executable: "jdtls".into(), args: vec![], env: vec![], trusted: None, lacks: None };
        let other = Launch { env: vec![("JAVA_HOME".into(), "/jdk".into())], ..l.clone() };
        assert_eq!(data_folder(Path::new("/x/app"), &l), data_folder(Path::new("/x/app"), &l), "stable");
        assert_ne!(data_folder(Path::new("/x/app"), &l), data_folder(Path::new("/y/app"), &l), "same name, another project");
        assert_ne!(data_folder(Path::new("/x/app"), &l), data_folder(Path::new("/x/app"), &other), "another launch");
        assert!(data_folder(Path::new("/x/app"), &l).starts_with("app-"));
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn python_roots_prefer_pyright_config_then_project_files_then_the_browsing_root() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let write = |p: &str| {
            std::fs::create_dir_all(w.join(p).parent().unwrap()).unwrap();
            std::fs::write(w.join(p), "").unwrap();
        };
        for p in ["pyproject.toml", "pkg/mod.py", "svc/pyproject.toml", "svc/app/main.py", "typed/pyrightconfig.json", "typed/sub/setup.py", "typed/sub/x.py", "loose/y.py"] {
            write(p);
        }
        assert_eq!(python_root(&w.join("pkg/mod.py"), Some(w), None).as_deref(), Some(w));
        assert_eq!(python_root(&w.join("svc/app/main.py"), Some(w), None).as_deref(), Some(&*w.join("svc")), "a nested project");
        assert_eq!(python_root(&w.join("typed/sub/x.py"), Some(w), None).as_deref(), Some(&*w.join("typed")), "pyrightconfig.json wins");
        assert_eq!(python_root(&w.join("svc/app/main.py"), Some(&w.join("svc/app")), None).as_deref(), Some(&*w.join("svc/app")), "never above the browsing root");
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("z.py"), "").unwrap();
        assert_eq!(python_root(&other.path().join("z.py"), Some(other.path()), None).as_deref(), Some(other.path()), "the browsing root");
        assert_eq!(python_root(&other.path().join("z.py"), None, None).as_deref(), Some(other.path()), "the file's folder");
        let py = Some(Language::Python);
        assert_eq!(origin(Path::new("/x/node_modules/pyright/dist/typeshed-fallback/stdlib/os/__init__.pyi"), py), "Pyright's bundled type stubs");
        assert_eq!(origin(Path::new("/usr/lib/python3.14/posixpath.py"), py), "the Python standard library");
        assert_eq!(origin(Path::new("/home/me/lib/python3x/tool.py"), py), "outside the project");
        assert_eq!(origin(Path::new("/h/.cargo/registry/src/x/lib.rs"), Some(Language::Rust)), "a Cargo dependency");
        assert_eq!(origin(Path::new("/usr/lib/python3.14/x.rs"), Some(Language::Rust)), "outside the project", "only the file's own provider's origins");
        assert!(is_tested("pyright 1.1.414", "1.1.414") && is_tested("v1.1.414-beta", "1.1.414") && !is_tested("pyright 1.1.4140", "1.1.414"));
        // An npm package's version, read through its bin symlink.
        let pkg = w.join("node_modules/pyright");
        std::fs::create_dir_all(pkg.join("dist")).unwrap();
        std::fs::write(pkg.join("package.json"), r#"{"name":"pyright","version":"1.2.3"}"#).unwrap();
        std::fs::write(pkg.join("langserver.index.js"), "").unwrap();
        std::fs::create_dir_all(w.join("bin")).unwrap();
        std::os::unix::fs::symlink(pkg.join("langserver.index.js"), w.join("bin/pyright-langserver")).unwrap();
        assert_eq!(package_version(&w.join("bin/pyright-langserver"), "pyright").as_deref(), Some("1.2.3"));
        assert_eq!(package_version(&w.join("pkg/mod.py"), "pyright"), None);
    }

    #[test]
    fn html_and_css_have_their_own_servers_found_on_path_or_inside_vs_code() {
        assert_eq!(for_language(Language::Html).map(|(_, p)| p.id), Some("vscode-html"));
        assert_eq!(for_language(Language::Css).map(|(_, p)| p.id), Some("vscode-css"));
        assert_eq!(for_language(Language::Tsx).map(|(_, p)| p.id), Some("typescript-language-server"), "TSX stays with TypeScript");
        // No project model: the browsing root, else the file's folder.
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("site/pages/a.html");
        assert_eq!(web_root(&file, Some(d.path())), Some(d.path().to_owned()));
        assert_eq!(web_root(&file, None), Some(d.path().join("site/pages")));
        assert_eq!(web_root(&file, Some(Path::new("/elsewhere"))), Some(d.path().join("site/pages")));
        // VS Code's built-in server, with the version of the VS Code shipping it.
        let app = d.path().join("code/resources/app");
        std::fs::create_dir_all(app.join("extensions/css-language-features/server/dist/node")).unwrap();
        std::fs::write(app.join("extensions/css-language-features/server/dist/node/cssServerMain.js"), "").unwrap();
        std::fs::write(app.join("extensions/css-language-features/package.json"), r#"{"name":"css-language-features","version":"10.0.0"}"#).unwrap();
        std::fs::write(app.join("package.json"), r#"{"name":"Code","version":"1.141.0"}"#).unwrap();
        let roots = ["/nonexistent", app.join("extensions").to_str().unwrap()].map(|r| r.to_string());
        let roots: Vec<&str> = roots.iter().map(String::as_str).collect();
        let css = PROVIDERS.iter().find(|p| p.id == "vscode-css").unwrap();
        let (script, version) = bundled_server(&roots, css.bundled.unwrap()).unwrap();
        assert!(script.ends_with("cssServerMain.js") && version == "VS Code 1.141.0", "{script:?} {version}");
        assert!(is_tested(&version, css.tested.unwrap()));
        assert_eq!(bundled_server(&roots, "html-language-features/server/dist/node/htmlServerMain.js"), None);
    }

    /// Ruby LSP runs in a bundle Bundler sets up: the project's own when it locks `ruby-lsp`, else one composed in the
    /// cache from installed gems, relocked only when its inputs change; nothing is written into the project.
    #[cfg(unix)]
    #[test]
    fn ruby_runs_in_a_bundle_composed_in_the_cache() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let write = |path: &Path, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        // `bundle` records how it was run, and fails while `fail` exists (or, for the Rails add-on, `no-rails`).
        let bin = d.path().join("bin");
        let log = d.path().join("bundle.log");
        write(&bin.join("bundle"), &format!("#!/bin/sh\necho \"$* $BUNDLE_GEMFILE $PWD $BUNDLE_PATH $RUBYOPT\" >> {0}\n[ -e {1} ] && echo 'Could not find gem ruby-lsp in locally installed gems' >&2 && exit 7\n[ -e {2} ] && grep -q ruby-lsp-rails \"$BUNDLE_GEMFILE\" && exit 7\nexit 0\n", log.display(), d.path().join("fail").display(), d.path().join("no-rails").display()));
        std::fs::set_permissions(bin.join("bundle"), std::fs::Permissions::from_mode(0o755)).unwrap();
        // Beside `ruby-lsp`, so it is the one run even with another `bundle` on PATH.
        let exe = bin.join("ruby-lsp");
        let env = [("PATH".to_string(), "/usr/bin:/bin".to_string())];
        let runs = || std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
        let var = |vars: &[(String, String)], k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let cache = d.path().join("cache/ruby-lsp");
        let app = d.path().join("app");
        let lock = "PATH\n  remote: engines/billing\n  specs:\n    billing (0.1)\n\nPATH\n  remote: /abs/gem\n  specs:\n    abs (1)\n\nGIT\n  remote: git@github.com:o/r.git\n  specs:\n\nDEPENDENCIES\n  billing!\n  rails (~> 8.0)\n";
        write(&app.join("Gemfile"), "gem \"rails\"\n");
        write(&app.join("Gemfile.lock"), lock);
        write(&app.join(".bundle/config"), "---\nBUNDLE_PATH: \"vendor/bundle\"\n");
        // Never above the opened folder: a Gemfile above it is not the project's bundle (Ruby LSP alone is composed).
        std::fs::create_dir_all(app.join("lib")).unwrap();
        let alone = ruby_env(&app.join("lib"), &cache, &exe, &env, &app.join("lib")).unwrap();
        assert!(!std::fs::read_to_string(var(&alone, "BUNDLE_GEMFILE").unwrap()).unwrap().contains("eval_gemfile"), "Ruby LSP alone");
        std::fs::remove_dir_all(&cache).unwrap();
        std::fs::remove_file(&log).unwrap();
        let vars = ruby_env(&app.join("lib"), &cache, &exe, &env, &app).unwrap();
        let composed = PathBuf::from(var(&vars, "BUNDLE_GEMFILE").unwrap());
        assert!(composed.starts_with(cache.join("bundles")) && composed.ends_with("Gemfile"), "{vars:?}");
        assert_eq!(std::fs::read_to_string(&composed).unwrap(), format!("# The project's bundle with Ruby LSP, composed by Lenz Code.\neval_gemfile({:?})\ngem \"ruby-lsp\", require: false\n", app.join("Gemfile").display().to_string()));
        assert_eq!(std::fs::read_to_string(composed.with_file_name("Gemfile.lock")).unwrap(), lock.replace("remote: engines/billing", &format!("remote: {}", app.join("engines/billing").display())), "relative path sources made absolute, others kept");
        assert!(var(&vars, "RUBYOPT").unwrap().starts_with("-rbundler/setup"), "{vars:?}");
        assert_eq!(var(&vars, "BUNDLE_APP_CONFIG"), Some(app.join(".bundle").display().to_string()));
        assert_eq!(var(&vars, "BUNDLE_PATH"), Some(app.join("vendor/bundle").display().to_string()), "the project's install path");
        // Locked from installed gems only, in the project, with the composed Gemfile; without bundler/setup itself.
        assert_eq!(runs(), [format!("lock --local {} {} {} ", composed.display(), app.display(), app.join("vendor/bundle").display())]);
        // The same inputs: not locked again; a changed lock: locked again.
        ruby_env(&app, &cache, &exe, &env, &app).unwrap();
        assert_eq!(runs().len(), 1);
        write(&app.join("Gemfile.lock"), &format!("{lock}\n"));
        ruby_env(&app, &cache, &exe, &env, &app).unwrap();
        assert_eq!(runs().len(), 2);
        // A failed lock stops the launch with bundler's words, and is retried next time.
        write(&app.join("Gemfile.lock"), lock);
        write(&d.path().join("fail"), "");
        let e = ruby_env(&app, &cache, &exe, &env, &app).unwrap_err();
        assert!(e.contains("bundle lock --local") && e.contains("Could not find gem ruby-lsp") && e.contains("bundle install"), "{e}");
        std::fs::remove_file(d.path().join("fail")).unwrap();
        ruby_env(&app, &cache, &exe, &env, &app).unwrap();
        assert_eq!(runs().len(), 4);
        // A project that locks ruby-lsp itself: its own bundle, nothing composed.
        let own = d.path().join("own");
        write(&own.join("Gemfile"), "gem \"ruby-lsp\"\n");
        write(&own.join("Gemfile.lock"), "GEM\n  specs:\n\nDEPENDENCIES\n  ruby-lsp (~> 0.26)\n");
        let vars = ruby_env(&own, &cache, &exe, &env, &own).unwrap();
        assert_eq!(var(&vars, "BUNDLE_GEMFILE"), Some(own.join("Gemfile").display().to_string()));
        assert_eq!(runs().len(), 4);
        // A Rails app: with the Rails add-on when it is installed, else without it.
        let rails = d.path().join("rails");
        write(&rails.join("Gemfile"), "gem \"rails\"\n");
        write(&rails.join("Gemfile.lock"), "GEM\n  specs:\n    railties (8.0.2)\n\nDEPENDENCIES\n  rails\n");
        let gemfile = PathBuf::from(var(&ruby_env(&rails, &cache, &exe, &env, &rails).unwrap(), "BUNDLE_GEMFILE").unwrap());
        assert!(std::fs::read_to_string(&gemfile).unwrap().ends_with("gem \"ruby-lsp-rails\", require: false\n"));
        write(&rails.join("Gemfile.lock"), "GEM\n  specs:\n    railties (8.0.3)\n\nDEPENDENCIES\n  rails\n");
        write(&d.path().join("no-rails"), "");
        ruby_env(&rails, &cache, &exe, &env, &rails).unwrap();
        assert!(!std::fs::read_to_string(&gemfile).unwrap().contains("ruby-lsp-rails"), "locked again without it");
        assert_eq!(runs().len(), 7);
        // No Gemfile at all: Ruby LSP alone.
        let bare = d.path().join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        let vars = ruby_env(&bare, &cache, &exe, &env, &bare).unwrap();
        assert!(std::fs::read_to_string(var(&vars, "BUNDLE_GEMFILE").unwrap()).unwrap().contains("gem \"ruby-lsp\", require: false\n"));
        for project in [&app, &own, &bare, &rails] {
            assert!(!project.join(".ruby-lsp").exists(), "nothing written into the project");
        }
        assert_eq!(std::fs::read_dir(&bare).unwrap().count(), 0);
        assert!(locks("DEPENDENCIES\n  ruby-lsp!\n", "ruby-lsp") && !locks("DEPENDENCIES\n  ruby-lsp-rails\n", "ruby-lsp") && !locks("GEM\n  specs:\n    ruby-lsp (0.26.11)\n", "ruby-lsp"));
    }

    #[test]
    fn ruby_roots_are_bundles_and_its_launch_never_composes_one_in_the_project() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("app");
        for f in ["Gemfile", "lib/a.rb", "engines/billing/Gemfile", "engines/billing/lib/b.rb", "scripts/c.rb"] {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), "").unwrap();
        }
        assert_eq!(ruby_root(&root.join("lib/a.rb"), Some(d.path()), None), Some(root.clone()));
        assert_eq!(ruby_root(&root.join("engines/billing/lib/b.rb"), Some(d.path()), None), Some(root.join("engines/billing")), "a nested bundle is its own project");
        std::fs::remove_file(root.join("Gemfile")).unwrap();
        assert_eq!(ruby_root(&root.join("scripts/c.rb"), Some(&root), None), Some(root.clone()), "no Gemfile: the browsing root");
        assert_eq!(ruby_root(&root.join("scripts/c.rb"), None, None), Some(root.join("scripts")));
        // Installed gems and RBS signatures by their install folders; a project's own `gems/` folder is not one.
        assert_eq!(origin(Path::new("/home/u/.local/share/gem/ruby/3.4.0/gems/thor-1.4.0/lib/thor.rb"), Some(Language::Ruby)), "an installed gem");
        assert_eq!(origin(Path::new("/usr/lib/ruby/gems/3.4.0/gems/rbs-4.2.0/core/file.rbs"), None), "RBS core signatures");
        assert_eq!(origin(Path::new("/usr/lib/ruby/3.4.0/set.rb"), Some(Language::Ruby)), "the Ruby standard library");
        assert_eq!(origin(Path::new("/work/gitlab/gems/gitlab-utils/lib/a.rb"), Some(Language::Ruby)), OUTSIDE);
        assert_eq!(origin(Path::new("/x/node_modules/a/b.yml"), None), OUTSIDE, "only a provider that navigates into a kind names its origin");
        assert!(!root.join(".ruby-lsp").exists() && !root.join("Gemfile").exists(), "nothing written into the project");
        assert_eq!(for_language(Language::Ruby).map(|(_, p)| p.id), Some("ruby-lsp"));
        // rust-analyzer's builds: a target folder per workspace in the cache (unless the shell names one).
        if std::env::var_os("CARGO_TARGET_DIR").is_none() {
            let env = rust_env(Path::new("/w/proj"), Path::new("/c/rust-analyzer"));
            assert_eq!(env[0].0, "CARGO_TARGET_DIR");
            assert!(env[0].1.starts_with("/c/rust-analyzer/proj-") && env[0].1.ends_with("/target"), "{env:?}");
            assert_ne!(env, rust_env(Path::new("/x/proj"), Path::new("/c/rust-analyzer")), "per workspace");
        }
        assert!(is_tested("rust-analyzer 1 (f8996691e9 2026-08-30)", "f8996691e9"), "a commit in parentheses");
        // Kotlin and Java each have their own server, never one for both.
        assert_eq!(for_language(Language::Kotlin).map(|(_, p)| p.id), Some("kotlin-lsp"));
        assert_eq!(for_language(Language::Java).map(|(_, p)| p.id), Some("jdtls"));
        let kotlin = for_language(Language::Kotlin).unwrap().1;
        assert_eq!(kotlin.workspace_data, Some("--system-path"));
        assert!(kotlin.fixed_args.contains(&"--data-sharing=none"));
        // Fixed arguments survive the user's own and are not part of the launch (its data folder stays).
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        std::fs::write(&file, r#"{"providers":{"jdtls":{"args":["--jvm-arg=-Xmx2G"],"settings":{"settings":{"java":{"format":{"enabled":false}}}}}}}"#).unwrap();
        let s = Settings::read(&file);
        let jdt = for_language(Language::Java).unwrap().1;
        assert_eq!(s.launch(jdt).args, ["--jvm-arg=-Xmx2G"]);
        assert_eq!(jdt.fixed_args, [JDT_NO_PROJECT_METADATA]);
        // Settings merge object by object: the user's `settings.java.format` keeps `settings.java.autobuild`.
        let init = s.initialization(jdt, None);
        assert_eq!((&init["settings"]["java"]["autobuild"]["enabled"], &init["settings"]["java"]["format"]["enabled"]), (&json!(false), &json!(false)));
        assert_eq!(init["extendedClientCapabilities"]["classFileContentsSupport"], json!(true));
    }

    #[test]
    fn settings_round_trip_and_override_roots_per_browsing_root() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("cfg/providers.json");
        assert_eq!(Settings::read(&file), Settings::default());
        let mut s = Settings::default();
        s.providers.entry("rust-analyzer".into()).or_default().roots.insert("/b".into(), "/b/ws".into());
        assert!(s.save(&file));
        let s = Settings::read(&file);
        let ra = &PROVIDERS[0];
        assert_eq!(s.root_override(ra, Some(Path::new("/b")), Path::new("/b/x.rs")).as_deref(), Some(Path::new("/b/ws")));
        assert_eq!(s.root_override(ra, Some(Path::new("/b")), Path::new("/c/x.rs")), None);
        assert_eq!(s.launch(ra), Launch { executable: "rust-analyzer".into(), args: vec![], env: vec![], trusted: None, lacks: None });
        assert!(!s.disabled(ra, Some(Path::new("/b"))));
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(Settings::read(&file), Settings::default());
    }

    #[test]
    fn the_html_server_reads_its_embedded_sections_and_formats_and_closes_tags_with_its_settings() {
        let html = PROVIDERS.iter().find(|p| p.id == "vscode-html").unwrap();
        let s: Settings = serde_json::from_value(serde_json::json!({ "providers": { "vscode-html": {
            "settings": { "format": { "indentInnerHtml": true }, "javascript": { "validate": { "enable": false } } }
        }}})).unwrap();
        // Its own section: formatting offered, embedded languages served, the user's `format` merged in.
        let own = s.configuration(html, None, Some("html"));
        assert_eq!((own["provideFormatter"].clone(), own["embeddedLanguages"].clone(), own["format"].clone()),
            (serde_json::json!(true), serde_json::json!({ "css": true, "javascript": true }), serde_json::json!({ "indentInnerHtml": true })));
        // The sections it reads for its <style> and <script> blocks: an object (a null `css` stops its validation),
        // the user's settings under that key when there are some.
        assert_eq!(s.configuration(html, None, Some("css")), serde_json::json!({}));
        assert_eq!(s.configuration(html, None, Some("js/ts")), serde_json::Value::Null, "an empty `js/ts` stops its script validation");
        assert_eq!(s.configuration(html, None, Some("javascript")), serde_json::json!({ "validate": { "enable": false } }));
        assert_eq!(s.configuration(html, None, Some("javascript.validate.enable")), serde_json::json!(false));
        assert_eq!(s.configuration(html, None, Some("editor")), serde_json::Value::Null, "only the sections it is known to read");
        let ra = &PROVIDERS[0];
        assert_eq!(s.configuration(ra, None, Some("css")), serde_json::Value::Null, "another provider reads no such section");
        // Closing tags as VS Code does, unless its setting is `false`.
        let close = html.auto_insert.as_ref().unwrap();
        assert_eq!((close.method, close.kind, close.triggers, close.setting), ("html/autoInsert", "autoClose", &['>', '/'][..], "autoClosingTags"));
        assert!(PROVIDERS.iter().filter(|p| p.auto_insert.is_some()).all(|p| p.id == "vscode-html"));
        // Tested both as VS Code's built-in server and as the npm package.
        let tested = html.tested.unwrap();
        assert!(is_tested("VS Code 1.141.0", tested) && is_tested("4.10.0", tested) && !is_tested("4.10.1", tested) && !is_tested("1.141.0 or 4.10.0", "1.141"));
    }

    #[test]
    fn the_yaml_server_downloads_nothing_unless_the_settings_allow_it() {
        let yaml = PROVIDERS.iter().find(|p| p.id == "yaml-language-server").unwrap();
        assert_eq!((yaml.languages, yaml.executable, yaml.args), (&[Language::Yaml][..], "yaml-language-server", &["--stdio"][..]));
        assert_eq!((yaml.language_id)(Language::Yaml, Path::new("a.yml")), "yaml");
        // Off by default: the SchemaStore catalog and Kubernetes CRD store; the formatter on (with `format` settings
        // that leave out `enable`, yaml-language-server 2.0.0 stops formatting).
        let none = Settings::default();
        let own = none.configuration(yaml, None, Some("yaml"));
        assert_eq!((own["schemaStore"]["enable"].clone(), own["kubernetesCRDStore"]["enable"].clone(), own["format"]["enable"].clone()),
            (serde_json::json!(false), serde_json::json!(false), serde_json::json!(true)));
        // Remote schemas are asked of Lenz, which refuses them.
        assert_eq!((yaml.registrations)(&none.initialization(yaml, None)), vec![("yaml/registerContentRequest", serde_json::Value::Null)]);
        let line = (yaml.environment.unwrap())(Path::new("/p"), &none.initialization(yaml, None), None, None).unwrap();
        assert!(line.starts_with("Schemas: local files only") && line.contains("not downloaded") && line.contains("remoteSchemas"), "{line}");
        // The user's schemas and formatting settings, global and per project; the `format` section it asks for alone.
        let s: Settings = serde_json::from_value(serde_json::json!({ "providers": { "yaml-language-server": {
            "settings": { "format": { "singleQuote": true }, "http": { "proxy": "http://proxy.invalid" } },
            "projects": { "/p": { "schemas": { "./schema.json": "config/*.yaml" } } },
        }}})).unwrap();
        let project = s.configuration(yaml, Some(Path::new("/p")), Some("yaml"));
        assert_eq!(project["schemas"], serde_json::json!({ "./schema.json": "/p/**/config/*.yaml" }), "its globs anchored at the root");
        assert_eq!(s.configuration(yaml, Some(Path::new("/p")), Some("yaml.format")), serde_json::json!({ "enable": true, "singleQuote": true }));
        assert_eq!(s.configuration(yaml, None, Some("yaml"))["schemas"], serde_json::Value::Null, "another project has no mapping");
        assert_eq!(s.configuration(yaml, None, Some("http")), serde_json::json!({ "proxy": "http://proxy.invalid" }));
        assert_eq!(none.configuration(yaml, None, Some("http")), serde_json::Value::Null);
        // Its indent size for suggestions and quick fixes: the root's `.editorconfig` for YAML, else YAML's two.
        let d = tempfile::tempdir().unwrap();
        assert_eq!(none.configuration(yaml, Some(d.path()), Some("[yaml]")), serde_json::json!({ "editor.tabSize": 2 }));
        std::fs::write(d.path().join(".editorconfig"), "root = true\n[*.{yaml,yml}]\nindent_style = tab\nindent_size = 4\n").unwrap();
        assert_eq!(none.configuration(yaml, Some(d.path()), Some("[yaml]")), serde_json::json!({ "editor.tabSize": 4 }));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1, "nothing written beside it");
        assert_eq!(none.configuration(yaml, Some(d.path()), Some("editor")), serde_json::json!({ "detectIndentation": false }));
        assert_eq!(none.configuration(&PROVIDERS[0], Some(d.path()), Some("[yaml]")), serde_json::Value::Null);
        let line = (yaml.environment.unwrap())(Path::new("/p"), &s.initialization(yaml, Some(Path::new("/p"))), None, None).unwrap();
        assert!(line.contains("1 schema mapping in providers.json"), "{line}");
        // Downloads only when the user turns them on: remote schemas, or SchemaStore (whose schemas are remote).
        for allow in [serde_json::json!({ "remoteSchemas": true }), serde_json::json!({ "schemaStore": { "enable": true } })] {
            let s: Settings = serde_json::from_value(serde_json::json!({ "providers": { "yaml-language-server": { "settings": allow } } })).unwrap();
            let options = s.initialization(yaml, None);
            assert_eq!((yaml.registrations)(&options), Vec::new(), "{allow}");
            let line = (yaml.environment.unwrap())(Path::new("/p"), &options, None, None).unwrap();
            assert!(line.contains("downloads remote schemas"), "{line}");
        }
        assert!(PROVIDERS.iter().all(|p| p.id == "yaml-language-server" || (p.registrations)(&serde_json::json!({})).is_empty()), "only it is told to ask");
        // Anchored globs: a hidden folder in the root is spelled out (its `**/` would not cross it); negations, absolute
        // globs and lists kept as written; glob characters in the root escaped.
        let anchored = yaml_anchored_globs(serde_json::json!({ "schemas": {
            "a.json": ["./config/*.yaml", "!config/skip.yaml", "/abs/*.yml"], "b.json": "*.yml", "c.json": 3 } }), Some(Path::new("/home/u/.config/app[1]/")));
        assert_eq!(anchored, serde_json::json!({ "schemas": {
            "a.json": ["/home/u/.config/app\\[1\\]/**/config/*.yaml", "!/home/u/.config/app\\[1\\]/**/config/skip.yaml", "/abs/*.yml"],
            "b.json": "/home/u/.config/app\\[1\\]/**/*.yml", "c.json": 3 } }));
        assert_eq!(yaml_anchored_globs(serde_json::json!({ "schemas": { "a.json": "*.yml" } }), None), serde_json::json!({ "schemas": { "a.json": "*.yml" } }));
    }

    #[test]
    fn bloods_server_is_found_where_its_installer_puts_it() {
        let d = tempfile::tempdir().unwrap();
        let blood = PROVIDERS.iter().find(|p| p.id == "blood").unwrap();
        let mut settings = Settings::default();
        settings.providers.entry("blood".into()).or_default().env.extend([("PATH".into(), "/none".into()), ("HOME".into(), d.path().display().to_string())]);
        let locate = blood.locate.expect("a lookup of its own");
        assert!(locate(d.path(), &settings.launch(blood)).unwrap_err().contains("not on PATH"));
        let own = d.path().join(".blood/bin/blood");
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, "").unwrap();
        assert_eq!(locate(d.path(), &settings.launch(blood)), Ok(own));
    }

    #[test]
    fn launch_settings_and_configuration_come_from_the_user_settings() {
        let ra = &PROVIDERS[0];
        let s: Settings = serde_json::from_value(serde_json::json!({ "providers": { "rust-analyzer": {
            "executable": "/opt/ra", "args": ["--log"], "env": { "PATH": "/opt/bin", "RA_LOG": "info" },
            "settings": { "checkOnSave": true, "cargo": { "features": "all" } }, "disabled": ["/b"]
        }}})).unwrap();
        let l = s.launch(ra);
        assert_eq!((l.executable, l.args), (PathBuf::from("/opt/ra"), vec!["--log".to_string()]));
        assert_eq!(s.launch(ra).path(), Some(std::ffi::OsStr::new("/opt/bin")));
        assert_eq!(s.initialization(ra, None), serde_json::json!({ "checkOnSave": true, "cargo": { "features": "all" } }), "the user's settings win");
        assert_eq!(s.configuration(ra, None, Some("rust-analyzer")), serde_json::json!({ "checkOnSave": true, "cargo": { "features": "all" } }));
        assert_eq!(s.configuration(ra, None, Some("rust-analyzer.cargo")), serde_json::json!({ "features": "all" }));
        assert_eq!(s.configuration(ra, None, Some("rust-analyzer.missing")), serde_json::Value::Null);
        assert_eq!(s.configuration(ra, None, Some("editor")), serde_json::Value::Null);
        assert_eq!(s.configuration(ra, None, Some("rust-analyzercargo")), serde_json::Value::Null, "a section boundary, not a prefix");
        // Defaults are answered too once the user sets something else.
        let only: Settings = serde_json::from_value(serde_json::json!({ "providers": { "rust-analyzer": { "settings": { "cargo": {} } } } })).unwrap();
        assert_eq!(only.configuration(ra, None, Some("rust-analyzer"))["checkOnSave"], false);
        assert_eq!(find_executable(Path::new("tool"), Some(std::ffi::OsStr::new(""))), None, "an empty PATH entry is not the current directory");
        assert!(s.disabled(ra, Some(Path::new("/b"))) && !s.disabled(ra, Some(Path::new("/c"))));
        // A PATH of the launch's own, without reading shell startup files.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("tool"), "").unwrap();
        assert_eq!(find_executable(Path::new("tool"), Some(d.path().as_os_str())), Some(d.path().join("tool")));
        assert_eq!(find_executable(Path::new("tool"), Some(std::ffi::OsStr::new("/nonexistent"))), None);
    }

    /// An answer replaces those given for folders inside it: Trust Parent Folder after Stay Restricted trusts the
    /// folder too, and Stay Restricted on a folder keeps a folder trusted inside it restricted as well.
    #[test]
    fn a_trust_answer_replaces_those_for_folders_inside_it() {
        let mut s = Settings::default();
        let (parent, child) = (PathBuf::from("/w"), PathBuf::from("/w/proj"));
        s.set_trust(child.join("vendor"), true);
        s.set_trust(child.clone(), false);
        s.set_trust(parent.clone(), true);
        assert_eq!(s.trust(&child), Trust::Trusted, "the declined folder inside is trusted with its parent");
        assert_eq!((s.trusted.iter().collect::<Vec<_>>(), s.declined.len()), (vec![&parent], 0));
        s.set_trust(child.join("svc"), true);
        s.set_trust(parent.clone(), false);
        assert_eq!(s.trust(&child.join("svc")), Trust::Declined);
        assert_eq!((s.trusted.len(), s.declined.iter().collect::<Vec<_>>()), (0, vec![&parent]));
        s.set_trust(PathBuf::from("/other"), true);
        s.set_trust(PathBuf::from("/w2"), true);
        s.set_trust(parent.clone(), true);
        assert_eq!(s.trusted.len(), 3, "folders beside it keep their answers (/w2 is not inside /w)");
    }

    /// The dialog's Stay Restricted keeps the answers for folders inside: a project trusted inside a folder kept
    /// restricted stays trusted (and bounds its own programs), while the folder itself is no longer trusted.
    #[test]
    fn staying_restricted_keeps_the_answers_for_folders_inside() {
        let mut s = Settings::default();
        let (parent, child) = (PathBuf::from("/w"), PathBuf::from("/w/proj"));
        s.set_trust(child.clone(), true);
        s.set_trust(child.join("vendor"), false);
        s.stay_restricted(parent.clone());
        assert_eq!((s.trust(&child.join("src")), s.trust(&child.join("vendor")), s.trust(&parent.join("other"))), (Trust::Trusted, Trust::Declined, Trust::Declined));
        assert_eq!(s.trusted_folder(&child.join("src")), Some(child.as_path()));
        s.set_trust(parent.clone(), true);
        s.stay_restricted(parent.clone());
        assert!(!s.trusted.contains(&parent) && s.declined.contains(&parent), "a folder is in one set at most");
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    /// The project's own programs are found no higher than the trusted folder deciding the workspace, nor than the
    /// opened folder: an opened folder that is not trusted never bounds them, through a link either.
    #[test]
    fn programs_are_found_only_inside_the_trusted_folder_deciding_the_workspace() {
        let d = tempfile::tempdir().unwrap();
        let m = std::fs::canonicalize(d.path()).unwrap().join("m");
        std::fs::create_dir_all(m.join("svc/src")).unwrap();
        std::fs::create_dir_all(m.join("other")).unwrap();
        let svc = m.join("svc");
        let s = Settings { trusted: [svc.clone()].into(), ..Default::default() };
        assert_eq!(trusted_bound(&svc.join("src"), &m, &s).as_deref(), Some(svc.as_path()), "not the opened folder above it");
        assert_eq!(trusted_bound(&svc.join("src"), &svc.join("src"), &s).as_deref(), Some(&*svc.join("src")), "nor above the opened folder");
        assert_eq!(trusted_bound(&m.join("other"), &m, &s), None, "not trusted");
        assert_eq!(trusted_bound(&svc, &m.join("other"), &s), None, "outside the bound");
        let all = Settings { trusted: [m.clone()].into(), ..Default::default() };
        assert_eq!(trusted_bound(&svc.join("src"), &m, &all).as_deref(), Some(m.as_path()));
        // A link in the untrusted opened folder to the trusted one: the link's own folder, never the folder holding it.
        std::os::unix::fs::symlink(&svc, m.join("other/link")).unwrap();
        assert_eq!(trusted_bound(&m.join("other/link/src"), &m, &s).as_deref(), Some(&*m.join("other/link")));
        let declined = Settings { trusted: [m.clone()].into(), declined: [svc.clone()].into(), ..Default::default() };
        assert_eq!(trusted_bound(&svc.join("src"), &m, &declined), None, "declined inside the trusted folder");
    }

    use crate::run_config::environment::tests::Scratch;

    /// The settings `own` with these choices: a folder, a language and a version's place in the scratch folder.
    fn choosing(s: &Scratch, own: Value, choices: &[(&str, &str, &str)]) -> Settings {
        let mut settings: Settings = serde_json::from_value(own).unwrap();
        for (folder, language, path) in choices {
            settings.tools[s.path(folder).to_str().unwrap()][*language]["environment"] = json!(s.path(path));
        }
        settings
    }

    fn by_id(id: &str) -> &'static Provider { PROVIDERS.iter().find(|p| p.id == id).unwrap() }

    /// How the server `id` is launched for the workspace `root`.
    fn launched(s: &Scratch, settings: &Settings, id: &str, root: &str) -> Launch {
        s.look(root, |look| settings.launched(by_id(id), None, look))
    }

    fn var(launch: &Launch, name: &str) -> Option<String> { launch.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()) }

    #[test]
    fn a_server_starts_with_the_choice_of_its_own_top_folder() {
        let s = Scratch::new();
        s.programs(&["home/sdk/go1.26.0/bin/go", "home/sdk/go1.26.0/src/runtime/a.go", "home/sdk/go1.25.1/bin/go", "home/sdk/go1.25.1/src/runtime/a.go", "shop/api/go.mod"]);
        let settings = choosing(&s, json!({ "providers": { "gopls": { "args": ["-v"], "env": { "PATH": "/own/bin", "GOFLAGS": "-mod=mod" } } } }), &[("shop", "go", "home/sdk/go1.26.0"), ("shop/api", "go", "home/sdk/go1.25.1")]);
        let launch = launched(&s, &settings, "gopls", "shop");
        assert_eq!((launch.executable.as_path(), launch.args.as_slice(), &launch.lacks), (Path::new("gopls"), ["-v".to_owned()].as_slice(), &None), "gopls itself is found as before");
        assert_eq!(var(&launch, "GOROOT"), Some(s.path("home/sdk/go1.26.0").display().to_string()));
        assert_eq!(var(&launch, "PATH"), Some(format!("{}:/own/bin", s.path("home/sdk/go1.26.0/bin").display())));
        assert_eq!(var(&launch, "GOFLAGS").as_deref(), Some("-mod=mod"));
        assert_ne!(launch, settings.launch(by_id("gopls")), "another server than the one without a choice");
        assert_eq!(var(&launched(&s, &settings, "gopls", "shop/api"), "GOROOT"), Some(s.path("home/sdk/go1.25.1").display().to_string()));
        assert_eq!(launched(&s, &settings, "gopls", "home"), settings.launch(by_id("gopls")), "no choice there");
    }

    #[test]
    fn servers_of_java_and_javascript_ignore_the_choice() {
        let s = Scratch::new();
        s.programs(&["v/go/bin/go", "v/go/src/runtime/a.go", "v/jdk/bin/java", "v/jdk/bin/javac", "v/node/bin/node", "v/ruby/bin/ruby", "v/ruby/bin/ruby-lsp", "v/py/bin/python3", "v/rust/bin/cargo", "v/rust/bin/rust-analyzer"]);
        let settings = choosing(&s, json!({}), &[("shop", "go", "v/go"), ("shop", "java", "v/jdk"), ("shop", "javascript", "v/node"), ("shop", "ruby", "v/ruby"), ("shop", "python", "v/py"), ("shop", "rust", "v/rust")]);
        let (mut same, mut other) = (Vec::new(), Vec::new());
        for p in PROVIDERS.iter() {
            let changed = launched(&s, &settings, p.id, "shop") != settings.launch(p) || settings.initialization(p, Some(&s.path("shop"))) != Settings::default().initialization(p, Some(&s.path("shop")));
            if changed { other.push(p.id) } else { same.push(p.id) }
        }
        other.sort_unstable();
        assert_eq!(other, ["gopls", "pyright", "ruby-lsp", "rust-analyzer"]);
        assert!(["jdtls", "typescript-language-server", "typescript-go"].iter().all(|id| same.contains(id)), "{same:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_chosen_ruby_brings_its_own_ruby_lsp() {
        let mut s = Scratch::new();
        s.programs(&["home/.local/share/mise/installs/ruby/3.4.13/bin/ruby", "home/.local/share/mise/installs/ruby/3.4.13/bin/ruby-lsp", "home/.local/share/mise/installs/ruby/3.4.13/lib/ruby/gems/3.4.0/a",
            "home/.rubies/ruby-3.3.1/bin/ruby", "home/.rubies/ruby-3.3.1/lib/ruby/gems/3.3.0/a", "home/.gem/ruby/3.3.1/bin/ruby-lsp",
            "sys/usr/bin/ruby", "sys/usr/lib/ruby/gems/3.2.0/a", "home/.gem/ruby/3.2.0/bin/ruby-lsp"]);
        // As Lenz installed it with another Ruby.
        let own = json!({ "providers": { "ruby-lsp": { "executable": "/lenz/servers/ruby-lsp/bin/ruby-lsp", "env": { "PATH": "/other/bin", "GEM_HOME": "/lenz/gems", "GEM_PATH": "/lenz/gems", "RUBYOPT": "-w" } } } });
        let settings = choosing(&s, own, &[("shop", "ruby", "home/.local/share/mise/installs/ruby/3.4.13"), ("shop/old", "ruby", "home/.rubies/ruby-3.3.1"), ("shop/sys", "ruby", "sys/usr/bin/ruby")]);
        s.programs(&["shop/old/Gemfile", "shop/sys/Gemfile"]);
        let launch = launched(&s, &settings, "ruby-lsp", "shop");
        assert_eq!((launch.executable.clone(), &launch.lacks), (s.path("home/.local/share/mise/installs/ruby/3.4.13/bin/ruby-lsp"), &None));
        assert_eq!((var(&launch, "GEM_HOME"), var(&launch, "GEM_PATH"), var(&launch, "RUBYOPT").as_deref()), (None, None, Some("-w")), "the other Ruby's gems are not seen");
        assert!(var(&launch, "PATH").unwrap().starts_with(s.path("home/.local/share/mise/installs/ruby/3.4.13/bin").to_str().unwrap()));
        assert_eq!(launched(&s, &settings, "ruby-lsp", "shop/old").executable, s.path("home/.gem/ruby/3.3.1/bin/ruby-lsp"), "chruby keeps gems at home");
        assert_eq!(launched(&s, &settings, "ruby-lsp", "shop/sys").executable, s.path("home/.gem/ruby/3.2.0/bin/ruby-lsp"), "installed for the user alone");
        s.set("GEM_HOME", "lenz/gems");
        assert_eq!(launched(&s, &settings, "ruby-lsp", "shop").executable, s.path("home/.local/share/mise/installs/ruby/3.4.13/bin/ruby-lsp"), "whatever Lenz was started with");
        // What erb_lint and haml-lint run with is the same.
        assert_eq!(ruby_provider_env(&settings, &s.path("shop")).iter().find(|(k, _)| k == "RUBYOPT").map(|(_, v)| v.as_str()), Some("-w"));
        assert!(path_in(&ruby_provider_env(&settings, &s.path("shop"))).unwrap().to_str().unwrap().contains("ruby/3.4.13/bin"));
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_server_says_which_command_installs_it() {
        let mut s = Scratch::new();
        s.programs(&["home/.rubies/ruby-3.3.1/bin/ruby", "home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/cargo", "home/.rustup/toolchains/1.90.0/bin/cargo", "home/.rustup/toolchains/1.90.0/bin/rust-analyzer",
            "home/.cargo/bin/rustup", "elsewhere/bin/rust-analyzer", "mine/bin/cargo", "other/bin/ruby-lsp"]);
        s.link("home/.cargo/bin/rust-analyzer", "rustup");
        s.set("PATH", "home/.cargo/bin");
        let choices = [("shop", "ruby", "home/.rubies/ruby-3.3.1"), ("shop", "rust", "home/.rustup/toolchains/stable-x86_64-unknown-linux-gnu")];
        let settings = choosing(&s, json!({ "providers": { "ruby-lsp": { "env": { "PATH": s.path("other/bin") } } } }), &choices);
        assert_eq!(launched(&s, &settings, "ruby-lsp", "shop").lacks, Some(format!("Ruby 3.3.1 has no ruby-lsp: run {} install ruby-lsp", s.path("home/.rubies/ruby-3.3.1/bin/gem").display())), "never another Ruby's");
        assert_eq!(launched(&s, &settings, "rust-analyzer", "shop").lacks.as_deref(), Some("This toolchain has no rust-analyzer: run rustup component add rust-analyzer --toolchain stable-x86_64-unknown-linux-gnu"));
        // One of the PATH that is not rustup's stand-in will do, and so does the user's own.
        let settings = choosing(&s, json!({ "providers": { "rust-analyzer": { "env": { "PATH": s.path("elsewhere/bin") } } } }), &choices);
        let launch = launched(&s, &settings, "rust-analyzer", "shop");
        assert_eq!((launch.lacks, launch.executable), (None, s.path("elsewhere/bin/rust-analyzer")));
        let settings = choosing(&s, json!({ "providers": { "rust-analyzer": { "executable": "/own/ra" } } }), &choices);
        let launch = launched(&s, &settings, "rust-analyzer", "shop");
        assert_eq!((launch.lacks, launch.executable), (None, "/own/ra".into()));
        let settings = choosing(&s, json!({}), &[("shop", "rust", "home/.rustup/toolchains/1.90.0")]);
        assert_eq!(launched(&s, &settings, "rust-analyzer", "shop").executable, s.path("home/.rustup/toolchains/1.90.0/bin/rust-analyzer"));
        let settings = choosing(&s, json!({}), &[("shop", "rust", "mine")]);
        assert_eq!(launched(&s, &settings, "rust-analyzer", "shop").lacks.as_deref(), Some("This toolchain has no rust-analyzer, and there is none on the PATH"));
        // A version that is gone starts no server on another one.
        let settings = choosing(&s, json!({}), &[("shop", "go", "home/sdk/go1.26.0"), ("shop", "python", "shop/.venv")]);
        assert!(launched(&s, &settings, "gopls", "shop").lacks.unwrap().ends_with("is gone. Choose another with Run › Choose Tools for This Project…"));
        assert!(launched(&s, &settings, "pyright", "shop").lacks.is_some());
    }

    #[test]
    fn a_toolchains_own_rust_analyzer_goes_before_the_copy_of_lenz() {
        let mut s = Scratch::new();
        let copy = s.path("config/servers/rust-analyzer/2026-12-28/rust-analyzer");
        s.programs(&["home/.rustup/toolchains/1.90.0/bin/cargo", "home/.rustup/toolchains/1.90.0/bin/rust-analyzer", "home/.rustup/toolchains/1.80.0/bin/cargo", "elsewhere/bin/rust-analyzer",
            "config/providers.json", "config/servers/rust-analyzer/2026-12-28/rust-analyzer"]);
        s.set("PATH", "elsewhere/bin");
        let of = |executable: &Path, toolchain: &str| {
            let settings = choosing(&s, json!({ "providers": { "rust-analyzer": { "executable": executable } } }), &[("shop", "rust", toolchain)]);
            let launch = launched(&s, &settings, "rust-analyzer", "shop");
            assert_eq!(launch.lacks, None);
            launch.executable
        };
        let (with, without) = ("home/.rustup/toolchains/1.90.0", "home/.rustup/toolchains/1.80.0");
        assert_eq!(of(&copy, with), s.path(with).join("bin/rust-analyzer"));
        assert_eq!(of(&copy, without), copy, "before any other on PATH");
        for toolchain in [with, without] { assert_eq!(of(Path::new("/own/rust-analyzer"), toolchain), Path::new("/own/rust-analyzer")) }
        // Deleted by hand: as if it had not been installed.
        std::fs::remove_file(&copy).unwrap();
        assert_eq!(of(&copy, without), s.path("elsewhere/bin/rust-analyzer"));
    }

    #[cfg(unix)]
    #[test]
    fn rustups_stand_in_without_the_component_is_no_program() {
        let s = Scratch::new();
        s.programs(&["home/.cargo/bin/rustup", "home/.rustup/toolchains/1.90.0/bin/cargo"]);
        s.link("home/.cargo/bin/rust-analyzer", "rustup");
        let ra = by_id("rust-analyzer");
        let launch = |path: &[&str]| Launch { env: vec![("PATH".into(), std::env::join_paths(path.iter().map(|p| s.path(p))).unwrap().into_string().unwrap()), ("RUSTUP_HOME".into(), s.path("home/.rustup").display().to_string())], ..Settings::default().launch(ra) };
        assert_eq!(program(ra, &s.path("shop"), &launch(&["home/.cargo/bin"])), Err("`rust-analyzer` on PATH is rustup's, and no toolchain has it: run rustup component add rust-analyzer".into()));
        s.programs(&["elsewhere/bin/rust-analyzer"]);
        assert_eq!(program(ra, &s.path("shop"), &launch(&["home/.cargo/bin", "elsewhere/bin"])), Ok(Program::At(s.path("elsewhere/bin/rust-analyzer"))));
        s.programs(&["home/.rustup/toolchains/1.90.0/bin/rust-analyzer"]);
        assert_eq!(program(ra, &s.path("shop"), &launch(&["home/.cargo/bin", "elsewhere/bin"])), Ok(Program::At(s.path("home/.cargo/bin/rust-analyzer"))));
    }

    #[test]
    fn a_program_that_the_settings_name_and_is_gone_is_looked_for() {
        let s = Scratch::new();
        s.programs(&["config/providers.json", "bin/gopls"]);
        let gopls = by_id("gopls");
        let launch = |executable: PathBuf, path: &str| Launch { executable, env: vec![("PATH".into(), s.path(path).display().to_string())], ..Settings::default().launch(gopls) };
        let kept = s.path("config/servers/gopls/bin/gopls");
        assert_eq!(program(gopls, &s.path("shop"), &launch(kept.clone(), "bin")), Ok(Program::At(s.path("bin/gopls"))));
        assert!(program(gopls, &s.path("shop"), &launch(kept.clone(), "none")).unwrap_err().starts_with("`gopls` was not found on PATH (1 directories searched;"));
        // One of the user's own is not replaced by another.
        let own = s.path("own/gopls");
        assert!(program(gopls, &s.path("shop"), &launch(own.clone(), "bin")).unwrap_err().starts_with(&format!("`{}` was not found", own.display())));
        s.programs(&["config/servers/gopls/bin/gopls"]);
        assert_eq!(program(gopls, &s.path("shop"), &launch(kept.clone(), "bin")), Ok(Program::At(kept)));
    }

    #[test]
    fn pyright_gets_the_chosen_python_unless_its_own_file_names_one() {
        let s = Scratch::new();
        s.programs(&["home/envs/data/bin/python3", "shop/env/bin/python", "shop/env/lib/python3.12/site-packages/a.py"]);
        let settings = choosing(&s, json!({ "providers": { "pyright": { "settings": { "pythonPath": "/usr/bin/python3" } } } }), &[("shop", "python", "home/envs/data")]);
        let (pyright, root) = (by_id("pyright"), s.path("shop"));
        let program = s.path("home/envs/data/bin/python3");
        assert_eq!(settings.initialization(pyright, Some(&root))["pythonPath"], json!(program));
        assert_eq!(settings.configuration(pyright, Some(&root), Some("python"))["pythonPath"], json!(program), "and when Pyright asks");
        assert_eq!(settings.initialization(pyright, None)["pythonPath"], "/usr/bin/python3");
        // Its own program and Node stay where they were: a conda environment may hold a Node of its own.
        assert_eq!(launched(&s, &settings, "pyright", "shop"), settings.launch(pyright));
        s.write("shop/pyrightconfig.json", r#"{ "venvPath": ".", "venv": "env" }"#);
        let configured = super::super::python::configured(&root, &settings.initialization(pyright, Some(&root)), &root).unwrap().unwrap();
        assert_eq!(configured.interpreter, Some(s.path("shop/env/bin/python")));
    }

    #[test]
    fn a_choice_inside_an_untrusted_folder_is_not_given_to_a_server() {
        let s = Scratch::new();
        s.programs(&["shop/.venv/bin/python3", "shop/.venv/pyvenv.cfg", "shop/api/a.py", "shop/sdk/bin/go", "shop/sdk/src/runtime/a.go", "home/envs/data/bin/python3"]);
        let mut settings = choosing(&s, json!({}), &[("shop", "python", "shop/.venv"), ("shop/api", "python", "shop/.venv/bin/python3"), ("shop", "go", "shop/sdk"), ("shop/web", "python", "home/envs/data")]);
        std::fs::create_dir(s.path("shop/web")).unwrap();
        let python = |settings: &Settings, root: &str| settings.initialization(by_id("pyright"), Some(&s.path(root))).get("pythonPath").cloned();
        assert_eq!((python(&settings, "shop"), python(&settings, "shop/api")), (None, None), "the project's own program");
        assert_eq!(python(&settings, "shop/web"), Some(json!(s.path("home/envs/data/bin/python3"))), "the user's own");
        assert_eq!(launched(&s, &settings, "gopls", "shop"), settings.launch(by_id("gopls")));
        let said = |settings: &Settings, id: &str, root: &str| environment::of_server_said(settings, id, &s.path(root));
        assert_eq!(said(&settings, "pyright", "shop").unwrap(), "Python: .venv, chosen for shop. It is in the project or beside it, so the server gets it only in a folder you trust");
        assert_eq!((said(&settings, "pyright", "shop/web").as_deref(), said(&settings, "jdtls", "shop")), (Some("Python: data (conda), chosen for web"), None));
        settings.set_trust(s.path("shop"), true);
        assert_eq!(said(&settings, "pyright", "shop").unwrap(), "Python: .venv, chosen for shop");
        let program = Some(json!(s.path("shop/.venv/bin/python3")));
        assert_eq!((python(&settings, "shop"), python(&settings, "shop/api")), (program.clone(), program));
        assert!(var(&launched(&s, &settings, "gopls", "shop"), "GOROOT").is_some());
    }

    #[test]
    fn an_environment_beside_projects_in_the_home_folder_is_the_users_own() {
        let s = Scratch::new();
        s.programs(&["home/miniconda3/bin/python3", "home/dev/shop/.venv/bin/python3", "home/dev/shop/api/a.py"]);
        let gives = |project: &str, python: &str| {
            let settings = choosing(&s, json!({}), &[(project, "python", python)]);
            settings.chosen_from(&crate::run_config::python::ENVIRONMENT, &s.path(project), &s.path("home")).unwrap().is_some()
        };
        assert!(gives("home/dev/shop", "home/miniconda3"), "conda's own folder holds no project");
        assert!(!gives("home/dev/shop/api", "home/dev/shop/.venv"), "the project around it is not trusted either");
    }

    #[test]
    fn an_entry_of_tools_that_lenz_does_not_know_takes_nothing_else_away() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("providers.json");
        for tools in [json!({ "/p": { "go": "/g/1" }, "/q": { "go": { "environment": "/g/2" } } }), json!({ "/p": { "go": { "environment": 26 } }, "/q": { "go": { "environment": "/g/2" } } }), json!({ "/p": [], "/q": { "go": { "environment": "/g/2" } } }), json!([])] {
            std::fs::write(&file, json!({ "trusted": ["/p"], "providers": { "gopls": { "args": ["-v"] } }, "tools": tools }).to_string()).unwrap();
            let mut s = Settings::read(&file);
            assert_eq!((s.trust(Path::new("/p")), s.launch(by_id("gopls")).args), (Trust::Trusted, vec!["-v".to_owned()]), "{tools}");
            assert_eq!(s.environment("go", Path::new("/p")), None, "{tools}");
            assert_eq!(s.environment("go", Path::new("/q/a")).is_some(), tools.is_object(), "{tools}");
            s.set_trust("/r".into(), true);
            assert!(s.save(&file));
            assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["tools"], tools);
        }
    }
}
