//! Capturing what an agent run reads: the project as the session shows it now, for answers on a worker.
use super::*;
use crate::agent::Workspace;
use crate::semantics::diagnostics::Severity;
use lenz_agent::tools::Diagnostic;
use std::collections::HashMap;

fn severity(s: Severity) -> String {
    match s { Severity::Error => "error", Severity::Warning => "warning", Severity::Information => "info", Severity::Hint => "hint" }.into()
}

impl Session {
    /// The open project for an agent run: its files and index as they are, open documents' text and their latest
    /// problems. `None` without a project folder. Cheap: shared snapshots, no file reads.
    pub fn agent_workspace(&self) -> Option<Workspace> {
        let project = self.state.project.as_ref()?;
        let root = std::fs::canonicalize(project.root()).unwrap_or_else(|_| project.root().to_path_buf());
        let relative = |path: &Path| -> Option<Arc<str>> {
            let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            let rel = real.strip_prefix(&root).or_else(|_| path.strip_prefix(project.root())).ok()?;
            Some(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/").into())
        };
        let mut workspace = Workspace::new(root.clone(), project.paths().into(), self.state.index.snapshot());
        let mut seen = std::collections::HashSet::new();
        for tab in &self.state.tabs {
            let Some(snapshot) = self.state.source(tab.id) else { continue };
            let Some(rel) = relative(&tab.source) else { continue };
            if !seen.insert(rel.clone()) { continue; }
            if let Some(found) = self.state.diagnostics(tab.id) {
                let items = found.items.iter().map(|d| Diagnostic {
                    line: snapshot.line_of(d.range.start.min(snapshot.len_bytes())) as u32 + 1, severity: severity(d.severity), message: d.message.clone(),
                }).collect();
                workspace = workspace.with_problems(rel.clone(), items);
            }
            workspace = workspace.with_open(rel, snapshot.clone());
        }
        let published = self.state.semantics.published_problems().chain(self.state.syntax_locations.iter().map(|(p, items)| (p.as_path(), items.as_slice())));
        let mut reported: HashMap<Arc<str>, Vec<Diagnostic>> = HashMap::new();
        for (path, items) in published {
            let Some(rel) = relative(path) else { continue };
            if seen.contains(&rel) { continue; }
            reported.entry(rel).or_default().extend(items.iter().map(|d| Diagnostic { line: d.line as u32 + 1, severity: severity(d.severity), message: d.message.clone() }));
        }
        for (rel, items) in reported { workspace = workspace.with_problems(rel, items); }
        Some(workspace.with_semantic(Arc::new(crate::agent::Bridge::new(self.tx.clone()))))
    }
}

impl Session {
    pub(super) fn agent_ask(&mut self, ask: crate::agent::AgentAsk) -> Effect {
        self.agent_asks.queue.push_back(ask);
        self.agent_pump();
        Effect::default()
    }

    /// Ask the next queued question once none is pending; one a server has not answered in time is given up.
    fn agent_pump(&mut self) {
        if let Some(current) = &self.agent_asks.current {
            if current.since.elapsed() < crate::agent::ANSWER_WAIT { return; }
            self.state.semantics.cancel_lane(semantics::Lane::Agent);
            if let Some(current) = self.agent_asks.current.take() { let _ = current.reply.send(Err(crate::agent::late())); }
        }
        while let Some(ask) = self.agent_asks.queue.pop_front() {
            self.agent_asks.next += 1;
            let request = self.agent_asks.next;
            let asked = match ask.question {
                crate::agent::AgentQuestion::At { ref path, language, line, columns, question } => self.state.semantics.ask_agent(path, language, line, columns, question, request),
                crate::agent::AgentQuestion::Item { session, ref item, question } => self.state.semantics.ask_agent_item(session, item.clone(), question, request).map(|()| session),
            };
            match asked {
                Ok(_) => {
                    self.agent_asks.current = Some(crate::agent::Pending { request, since: std::time::Instant::now(), reply: ask.reply });
                    return;
                }
                Err(e) => { let _ = ask.reply.send(Err(e)); }
            }
        }
    }

    pub(super) fn agent_reply(&mut self, reply: semantics::Reply) -> Effect {
        if let Some(current) = self.agent_asks.current.take_if(|c| c.request == reply.request) {
            let _ = current.reply.send(reply.result.map(|value| crate::agent::AgentReply { value, session: reply.session }));
        }
        self.agent_pump();
        Effect::default()
    }
}
