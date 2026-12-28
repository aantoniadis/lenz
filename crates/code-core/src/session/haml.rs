//! Haml authoring shared by the GUI and terminal. Markup suggestions never come from an HTML server.
use super::*;
use crate::text::{EditKind, TextEdit};

impl Session {
    pub(super) fn haml_markup_available(&self) -> bool {
        let Some(snapshot) = self.state.current_source().filter(|d| crate::template::Kind::of(d.source()) == Some(crate::template::Kind::Haml) && !d.is_large()) else { return false };
        let Some(caret) = self.state.selection().filter(|s| s.anchor == s.head).map(|s| s.head) else { return false };
        let Some(line) = snapshot.line_range(snapshot.line_of(caret)).filter(|r| r.len() <= 16384) else { return false };
        snapshot.range(line.clone()).is_some_and(|text| crate::template::haml_markup(&text, caret.saturating_sub(line.start)).is_some())
    }

    pub(super) fn haml_completion(&mut self, trigger: CompletionTrigger) -> Option<Effect> {
        let tab = self.state.active?;
        let snapshot = self.state.view(tab)?.snapshot().clone();
        if crate::template::Kind::of(snapshot.source()) != Some(crate::template::Kind::Haml) || snapshot.is_large() { return None; }
        let caret = self.state.selection().filter(|s| s.anchor == s.head)?.head;
        let line = snapshot.line_range(snapshot.line_of(caret))?;
        // Completion inspects a bounded line window, never materializes the draft on input.
        if line.len() > 16384 { return None; }
        let text = snapshot.range(line.clone())?;
        let at = caret.checked_sub(line.start)?;
        let (word, end, names, attribute) = crate::template::haml_markup(&text, at)?;
        if self.text_action_disabled(CommandId::Completion).is_some() { return Some(Effect::default()); }
        self.cancel_completion();
        let items = names.iter().map(|&name| {
            let value = if attribute { format!("{name}=\"\"") } else { name.to_owned() };
            Suggestion::local(name.into(), Some(if attribute { "Haml attribute" } else { "Haml tag" }.into()), &value, line.start + word..line.start + end, name, false)
        }).collect();
        self.state.completion = Suggestions::local(tab, trigger, &snapshot, (line.start + word, caret), items);
        if self.state.completion.is_none() && trigger == CompletionTrigger::Manual { self.state.messages.push("Code completion: no Haml markup names match".into()); }
        Some(Effect { repaint: true, ..Effect::default() })
    }

    pub(super) fn haml_newline(&mut self, newline: &str) -> Option<Effect> {
        let (tab, expected, ranges) = self.selection_ranges()?;
        let snapshot = self.state.view(tab)?.snapshot().clone();
        if crate::template::Kind::of(snapshot.source()) != Some(crate::template::Kind::Haml) { return None; }
        let unit = self.indent_unit();
        let mut edits = Vec::with_capacity(ranges.len());
        for range in ranges {
            let start = snapshot.line_range(snapshot.line_of(range.start))?.start;
            if range.start.saturating_sub(start) > 16384 { return None; }
            let before = snapshot.range(start..range.start)?;
            let indent = crate::template::haml_indent(&before, unit.width);
            edits.push(TextEdit { range, text: format!("{newline}{indent}").into() });
        }
        Some(self.edit(tab, expected, edits, EditKind::Replace))
    }
}

/// Explicit formatting with the installed haml-lint and the project's .haml-lint.yml. The unsaved
/// template travels only on stdin. Haml is compiled for syntax validation, never rendered or evaluated.
/// Safe autocorrections are one draft transaction; haml-lint never writes the source file. Its configuration and bundle
/// are looked for no higher than the opened folder (else the trusted folder holding the template, else its own folder),
/// and it runs only in a folder the user trusts (it loads the project's bundle and RuboCop configuration), with its
/// configuration and bundle found in the trusted folder deciding it; Bundler is named that bundle's Gemfile, so it
/// does not look for one above.
pub(super) fn format(doc: &Document, organize: bool, project: Option<&Path>, settings: &semantics::provider::Settings) -> format_work::ToolResult {
    use format_work::ToolResult;
    if organize { return ToolResult::Unavailable("Haml templates have no imports to organize".into()); }
    let cwd = doc.source().parent().unwrap_or(Path::new("/"));
    let within = semantics::provider::lookup_bound(doc.source(), project, settings).unwrap_or_else(|| cwd.to_owned());
    let dirs = || cwd.ancestors().take_while(|d| d.starts_with(&within));
    const UNCONFIGURED: &str = "no .haml-lint.yml configures this template; install haml-lint and configure it for the project to format Haml";
    if !dirs().any(|d| d.join(".haml-lint.yml").is_file()) { return ToolResult::Unavailable(UNCONFIGURED.into()); }
    // Trusted, only what is in the trusted folder deciding it: never an opened folder holding it that is not trusted.
    let Some(within) = semantics::provider::trusted_bound(cwd, &within, settings) else { return format_work::restricted(doc.source(), format_work::HAML_RUNS) };
    let dirs = || cwd.ancestors().take_while(|d| d.starts_with(&within));
    if !dirs().any(|d| d.join(".haml-lint.yml").is_file()) { return ToolResult::Unavailable(UNCONFIGURED.into()); }
    // The Ruby `providers.ruby-lsp` selects, as for erb_lint and test runs: its environment, and its `PATH` to look on.
    let mut env = semantics::provider::ruby_provider_env(settings, cwd);
    let inherited = std::env::var_os("PATH");
    let path = semantics::provider::path_in(&env).map(std::ffi::OsStr::to_owned).or(inherited);
    let Some(ruby) = semantics::provider::find_executable(Path::new("ruby"), path.as_deref()) else {
        return ToolResult::Unavailable("Ruby with haml and haml_lint is required for Haml formatting; Lenz never installs gems".into());
    };
    // Haml's parser checks structure without running the generated Ruby. Exit 65 means haml-lint
    // made safe corrections (or found uncorrectable style offenses); syntax errors exit 1 here.
    let script = "require 'haml_lint'; require 'haml_lint/cli'; require 'stringio'; text = STDIN.read; Haml::Engine.new.call(text); $stdin = StringIO.new(text); $stdout = StringIO.new; status = HamlLint::CLI.new.run(ARGV); out = $stdout.string; abort('haml-lint returned no source (the file may be excluded)') if !text.empty? && out.empty?; Haml::Engine.new.call(out); STDOUT.write(out); exit status";
    let mut args = vec!["-E".into(), "UTF-8:UTF-8".into(), "-e".into(), script.into(), "--".into(), "--stdin".into(), doc.source().display().to_string(),
        "--stderr".into(), "--auto-correct-only".into(), "--no-parallel".into()];
    let executable = if let Some(gemfile) = locked_gemfile(cwd, &within) {
        let Some(bundle) = semantics::provider::find_executable(Path::new("bundle"), path.as_deref()) else {
            return ToolResult::Failed("the project locks haml_lint but bundle is unavailable; no other formatter was run".into());
        };
        args.splice(0..0, ["exec".into(), ruby.display().to_string()]);
        env.push(("BUNDLE_GEMFILE".to_owned(), gemfile.display().to_string()));
        bundle
    } else { ruby };
    match semantics::runtime::run_with_input_env(&executable, &args, doc.text(), cwd, std::time::Duration::from_secs(20), &[0, 65], &env) {
        Ok(text) => {
            // Autocorrection may normalize LF internally; each original line ending is preserved when
            // the line count stays equal. Otherwise use the document's first ending for new lines.
            let text = preserve_endings(doc.text(), &text);
            let edit = (text != doc.text().as_ref()).then(|| TextEdit { range: 0..doc.text().len(), text: text.into() });
            ToolResult::Formatted { tool: "haml-lint", edit }
        }
        Err(why) => ToolResult::Failed(format!("haml-lint: {why}")),
    }
}

/// The Gemfile of the nearest bundle at or above `cwd`, no higher than `within`, when its lock has haml_lint: the bundle
/// haml-lint runs in, named to Bundler (`BUNDLE_GEMFILE`) so that it does not look for one above.
fn locked_gemfile(cwd: &Path, within: &Path) -> Option<PathBuf> {
    let dir = cwd.ancestors().take_while(|d| d.starts_with(within)).find(|d| d.join("Gemfile.lock").is_file())?;
    std::fs::read_to_string(dir.join("Gemfile.lock")).ok().filter(|lock| lock.contains("\n    haml_lint (")).map(|_| dir.join("Gemfile"))
}

fn preserve_endings(old: &str, new: &str) -> String {
    let endings: Vec<_> = old.split_inclusive('\n').map(|l| if l.ends_with("\r\n") { "\r\n" } else if l.ends_with('\n') { "\n" } else { "" }).collect();
    let count = new.split_inclusive('\n').count();
    let fallback = endings.iter().copied().find(|e| !e.is_empty()).unwrap_or("\n");
    let mut out = String::with_capacity(new.len());
    for (i, line) in new.split_inclusive('\n').enumerate() {
        out.push_str(line.trim_end_matches(['\r', '\n']));
        let ending = if count == endings.len() { endings.get(i).copied().unwrap_or(fallback) } else if line.ends_with('\n') { fallback } else { "" };
        out.push_str(ending);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// haml-lint loads the project's bundle and RuboCop configuration: in a folder the user does not trust it never
    /// runs (nothing is looked up on PATH either), and its configuration is never looked for above the opened folder.
    #[test]
    fn haml_lint_runs_only_in_a_trusted_folder_and_is_configured_within_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let file = root.join("views/a.html.haml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "%p a\n").unwrap();
        std::fs::write(dir.path().join(".haml-lint.yml"), "linters: {}\n").unwrap();
        let doc = Document::decode(file.clone(), 1, b"%p a\n");
        let none = semantics::provider::Settings::default();
        let unavailable = |r: format_work::ToolResult| matches!(r, format_work::ToolResult::Unavailable(why) if why.starts_with("no .haml-lint.yml"));
        assert!(unavailable(format(&doc, false, Some(&root), &none)), "a configuration above the opened folder is not the project's");
        assert!(unavailable(format(&doc, false, None, &none)), "nor, with no folder open, above the template's own folder");
        std::fs::write(root.join(".haml-lint.yml"), "linters: {}\n").unwrap();
        assert!(matches!(format(&doc, false, Some(&root), &none), format_work::ToolResult::Restricted(runs, _) if runs == format_work::HAML_RUNS));
        let declined = semantics::provider::Settings { declined: [std::fs::canonicalize(&root).unwrap()].into(), ..Default::default() };
        assert!(matches!(format(&doc, false, Some(&root), &declined), format_work::ToolResult::Restricted(..)));
    }

    /// A folder trusted inside an opened folder that is not: haml-lint's configuration and bundle come from the trusted
    /// folder only, and Bundler is named that bundle's Gemfile (it would look above the template otherwise).
    #[test]
    fn haml_lint_in_a_trusted_folder_uses_nothing_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let opened = std::fs::canonicalize(dir.path()).unwrap();
        let svc = opened.join("svc");
        let file = svc.join("views/a.html.haml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "%p a\n").unwrap();
        std::fs::write(opened.join(".haml-lint.yml"), "linters: {}\n").unwrap();
        let doc = Document::decode(file.clone(), 1, b"%p a\n");
        let trusted = semantics::provider::Settings { trusted: [svc.clone()].into(), ..Default::default() };
        let unconfigured = |r: format_work::ToolResult| matches!(r, format_work::ToolResult::Unavailable(why) if why.starts_with("no .haml-lint.yml"));
        assert!(unconfigured(format(&doc, false, Some(&opened), &trusted)), "the opened folder's configuration is not the trusted folder's");
        std::fs::write(opened.join("Gemfile.lock"), "GEM\n  specs:\n    haml_lint (0.1)\n").unwrap();
        assert_eq!(locked_gemfile(file.parent().unwrap(), &svc), None, "a bundle above the trusted folder");
        assert_eq!(locked_gemfile(file.parent().unwrap(), &opened), Some(opened.join("Gemfile")));
        std::fs::write(svc.join("Gemfile.lock"), "GEM\n  specs:\n    rake (13)\n").unwrap();
        assert_eq!(locked_gemfile(file.parent().unwrap(), &opened), None, "the nearest bundle does not lock haml_lint");
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn haml_lint_runs_on_the_ruby_that_providers_ruby_lsp_selects() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let (app, bin) = (root.join("app"), root.join("rubies/3.3/bin"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(app.join(".haml-lint.yml"), "").unwrap();
        let file = app.join("view.html.haml");
        // A stand-in Ruby only the provider's PATH names: it records its gem environment and gives the text back.
        std::fs::write(bin.join("ruby"), "#!/bin/sh\nprintf '%s %s' \"$GEM_HOME\" \"$GEM_PATH\" > \"$(dirname \"$0\")/seen\"\ncat\n").unwrap();
        std::fs::set_permissions(bin.join("ruby"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let doc = Document::decode(file, 1, b"%p hi\n");
        let env = [("GEM_HOME", "/gems/3.3".to_owned()), ("GEM_PATH", "/gems/3.3@global".to_owned()), ("PATH", format!("{}:/usr/bin:/bin", bin.display()))];
        let ruby = semantics::provider::ProviderSettings { env: env.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), ..Default::default() };
        let settings = semantics::provider::Settings { trusted: [app.clone()].into(), providers: [("ruby-lsp".to_owned(), ruby)].into(), ..Default::default() };
        assert!(matches!(format(&doc, false, Some(&app), &settings), format_work::ToolResult::Formatted { tool: "haml-lint", edit: None }));
        assert_eq!(std::fs::read_to_string(bin.join("seen")).unwrap(), "/gems/3.3 /gems/3.3@global", "the provider's Ruby ran, with its gem environment");
    }

    #[test]
    fn mixed_line_endings_and_missing_final_newline_survive_haml_formatting() {
        assert_eq!(preserve_endings("%p a\r\n%p b\n%p c", "%p A\n%p B\n%p C\n"), "%p A\r\n%p B\n%p C");
    }
    #[test]
    #[ignore = "requires Ruby with haml 7.5.1, haml_lint 0.78.0 and rubocop; run alone"]
    fn real_haml_formatter_never_executes_the_draft_and_refuses_missing_output() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("view.html.haml");
        let text = "= File.write('sentinel', 'executed')\r\n%p= 1+2";
        std::fs::write(&file, text).unwrap();
        let config = dir.path().join(".haml-lint.yml");
        std::fs::write(&config, "linters:\n  FinalNewline:\n    enabled: false\n").unwrap();
        let doc = Document::decode(file.clone(), 1, text.as_bytes());
        let trusted = semantics::provider::Settings { trusted: [std::fs::canonicalize(dir.path()).unwrap()].into(), ..Default::default() };
        let format_work::ToolResult::Formatted { edit: Some(edit), .. } = format(&doc, false, Some(dir.path()), &trusted) else { panic!("haml-lint must format the fixture") };
        assert!(edit.text.contains("1 + 2"));
        assert!(!edit.text.ends_with('\n'));
        assert!(!dir.path().join("sentinel").exists(), "template code never executes");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        std::fs::write(&config, "exclude:\n  - '**/*.haml'\n").unwrap();
        let excluded = format(&doc, false, Some(dir.path()), &trusted);
        println!("excluded result: {excluded:?}");
        assert!(!matches!(&excluded, format_work::ToolResult::Formatted { edit: Some(e), .. } if e.text.is_empty()), "an excluded file must not become an empty replacement");
        let bad = Document::decode(file, 2, b"%p{invalid\n");
        assert!(matches!(format(&bad, false, Some(dir.path()), &trusted), format_work::ToolResult::Failed(_)));
    }
}
