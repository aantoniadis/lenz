//! A Sketch's Cases from the project, on a worker: the unit's parameters and branches (from its syntax), the
//! variants of the types its parameters name (from the unit's file, else the files the index says declare them) and
//! what its callers pass (`call_sites`).
use std::collections::HashMap;
use std::path::Path;

use lenz_agent::result::{Anchor, Lines};
use lenz_agent::result::sketch::Case;
use lenz_agent::tools::{Answer, Cancel, Place};
use lenz_content::highlight::{self, Language, cases};

use super::sketch::{self, Calls, Proposal};
use super::{Workspace, cancelled, word_in};

/// Files read for one type's variants, at most.
const MAX_TYPE_FILES: usize = 4;

/// The Cases Lenz proposes for a unit, the parameters a typed Case may name, and what the proposals rest on.
pub struct Proposed {
    pub subjects: Vec<String>,
    pub proposals: Vec<Proposal>,
    pub note: String,
}

impl Workspace {
    /// The unit's language and syntax: its parameters and the branches in its body.
    pub(crate) fn unit_syntax(&self, unit: &Anchor, cancel: &Cancel) -> Result<(Language, cases::Unit), String> {
        let text = self.text_of(&unit.file)?;
        let first = text.lines().next().unwrap_or_default();
        let language = highlight::detect(Path::new(&unit.file), first).filter(|l| cases::has_cases(*l))
            .ok_or_else(|| format!("Lenz does not read Cases in {}", unit.file))?;
        let name = unit.symbol.clone().unwrap_or_default();
        let current = cancel.clone();
        let lines = (unit.start.saturating_sub(1), unit.end.saturating_sub(1));
        let found = cases::unit_while(language, text, lines, name.clone(), move || !current.is_cancelled());
        if cancel.is_cancelled() { return Err(cancelled()); }
        found.map(|u| (language, u)).ok_or_else(|| format!("Lenz cannot read `{name}` in {}", unit.file))
    }

    /// The variants of each type the parameters name.
    fn variants(&self, language: Language, unit: &Anchor, syntax: &cases::Unit, cancel: &Cancel) -> HashMap<String, Vec<String>> {
        let mut out = HashMap::new();
        for ty in syntax.parameters.iter().filter_map(|p| p.ty.clone()) {
            if out.contains_key(&ty) || cancel.is_cancelled() { continue; }
            let declaring = self.index.iter().filter(|(_, items)| items.iter().any(|i| *i.decl.name == *ty
                && matches!(i.decl.kind, highlight::DeclKind::Type | highlight::DeclKind::Interface | highlight::DeclKind::Module)))
                .map(|(file, _)| file.to_string());
            let files: Vec<String> = std::iter::once(unit.file.clone()).chain(declaring).take(MAX_TYPE_FILES + 1).collect();
            for file in files {
                let Ok(text) = self.text_of(&file) else { continue };
                let lang = highlight::detect(Path::new(&file), text.lines().next().unwrap_or_default()).unwrap_or(language);
                let current = cancel.clone();
                if let Some(found) = cases::variants_while(lang, text, ty.clone(), move || !current.is_cancelled()) {
                    out.insert(ty.clone(), found);
                    break;
                }
            }
        }
        out
    }

    /// What each call of the unit passes.
    fn calls(&self, unit: &Anchor, cancel: &Cancel) -> Result<Calls, String> {
        let name = unit.symbol.clone().unwrap_or_default();
        let text = self.text_of(&unit.file)?;
        let line = text.lines().enumerate().skip(unit.start.saturating_sub(1) as usize).take((unit.end + 1).saturating_sub(unit.start) as usize)
            .find(|(_, l)| word_in(l, &name).is_some()).map_or(unit.start, |(n, _)| n as u32 + 1);
        let Answer::CallSites { calls, unread, .. } = self.call_sites(&Place { file: unit.file.clone(), line, symbol: name }, cancel)? else { return Ok(Calls::default()) };
        let calls = calls.into_iter().map(|c| c.passed.into_iter().map(|p| (p.parameter, p.text)).collect()).collect();
        Ok(Calls { calls, unread })
    }

    /// The Cases to propose for `unit`.
    pub(crate) fn propose_cases(&self, unit: &Anchor, cancel: &Cancel) -> Result<Proposed, String> {
        let (language, syntax) = self.unit_syntax(unit, cancel)?;
        let variants = self.variants(language, unit, &syntax, cancel);
        let calls = self.calls(unit, cancel).unwrap_or_default();
        if cancel.is_cancelled() { return Err(cancelled()); }
        let proposals = sketch::propose(&syntax, &variants, &calls, language == Language::Bash);
        let read = match calls.calls.len() { 1 => "1 call read".to_owned(), n => format!("{n} calls read") };
        let note = if calls.unread > 0 { format!("{read} · {} references not read", calls.unread) } else { read };
        Ok(Proposed { subjects: syntax.parameters.into_iter().map(|p| p.name).collect(), proposals, note })
    }

    /// The unit's lines that cannot run for `case`, from the branches that test its subject.
    pub(crate) fn proven_lines(&self, unit: &Anchor, case: &Case, cancel: &Cancel) -> Vec<Lines> {
        let Ok((language, syntax)) = self.unit_syntax(unit, cancel) else { return Vec::new() };
        sketch::proven(&syntax.branches, &case.subject, &case.value, language == Language::Bash)
    }
}
