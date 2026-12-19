//! A Sketch's Cases from the project, on a worker: the unit's parameters and branches (from its syntax), the
//! variants of the types its parameters name (from the unit's file, else the files the index says declare them) and
//! what its callers pass (`call_sites`). A class's states come the same way from its fields, the branches in its
//! methods and the constants its code assigns to its fields.
use std::collections::HashMap;
use std::path::Path;

use lenz_agent::result::{Anchor, Lines};
use lenz_agent::result::sketch::Case;
use lenz_agent::tools::{Answer, Cancel, Place};
use lenz_content::highlight::{self, Language, cases};

use super::sketch::{self, Calls, Proposal, Scope};
use super::{Workspace, cancelled, word_in};

/// Files read for one type's variants, at most.
const MAX_TYPE_FILES: usize = 4;

/// The Cases Lenz proposes for a unit, the parameters a typed Case may name, and what the proposals rest on.
pub struct Proposed {
    pub subjects: Vec<String>,
    pub proposals: Vec<Proposal>,
    pub note: String,
    /// The unit as read, when it covers more than the picker was opened on: a Rust type's struct and every impl of it.
    pub unit: Option<Anchor>,
}

/// Languages whose files can declare each other's types: Java and Kotlin, JavaScript and TypeScript.
fn family(language: Language) -> Language {
    match language {
        Language::Kotlin => Language::Java,
        Language::TypeScript | Language::Tsx => Language::JavaScript,
        other => other,
    }
}

impl Workspace {
    /// The unit's language and syntax: its parameters and the branches in its body.
    pub(crate) fn unit_syntax(&self, unit: &Anchor, cancel: &Cancel) -> Result<(Language, cases::Unit), String> {
        let text = self.text_of(&unit.file)?;
        let first = text.lines().next().unwrap_or_default();
        let language = highlight::detect(Path::new(&unit.file), first).filter(|l| cases::has_cases(*l))
            .ok_or_else(|| format!("Lenz does not read Cases in {}", unit.file))?;
        let current = cancel.clone();
        let lines = (unit.start.saturating_sub(1), unit.end.saturating_sub(1));
        let found = cases::unit_while(language, text, lines, unit.symbol.clone(), move || !current.is_cancelled());
        if cancel.is_cancelled() { return Err(cancelled()); }
        found.map(|u| (language, u)).ok_or_else(|| match &unit.symbol {
            Some(name) => format!("Lenz cannot read `{name}` in {}", unit.file),
            None => format!("Lenz cannot read the function at {}:{}", unit.file, unit.start),
        })
    }

    /// The class's language and state: its fields, its methods' branches and what its code assigns to its fields.
    pub(crate) fn class_syntax(&self, unit: &Anchor, cancel: &Cancel) -> Result<(Language, cases::Class), String> {
        let text = self.text_of(&unit.file)?;
        let first = text.lines().next().unwrap_or_default();
        let language = highlight::detect(Path::new(&unit.file), first).filter(|l| cases::has_cases(*l))
            .ok_or_else(|| format!("Lenz does not read states in {}", unit.file))?;
        let name = unit.symbol.clone().unwrap_or_else(|| unit.file.clone());
        let current = cancel.clone();
        let lines = (unit.start.saturating_sub(1), unit.end.saturating_sub(1));
        let found = cases::class_while(language, text, lines, name.clone(), move || !current.is_cancelled());
        if cancel.is_cancelled() { return Err(cancelled()); }
        found.map(|c| (language, c)).ok_or_else(|| format!("Lenz cannot read the class `{name}` in {}", unit.file))
    }

    /// The variants of each type the parameters (or fields) name.
    fn variants(&self, language: Language, unit: &Anchor, parameters: &[cases::Typed], cancel: &Cancel) -> HashMap<String, Vec<String>> {
        let mut out = HashMap::new();
        for ty in parameters.iter().filter_map(|p| p.ty.clone()) {
            if out.contains_key(&ty) || cancel.is_cancelled() { continue; }
            // Only files of the unit's language family declare its types: a Rust `Status` is not a Python one.
            let same = |file: &str| highlight::detect(Path::new(file), "").is_some_and(|l| family(l) == family(language));
            let declaring = self.index.iter().filter(|(file, items)| same(file) && items.iter().any(|i| *i.decl.name == *ty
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

    /// What each call of the unit passes; a function without a name has no calls to find.
    fn calls(&self, unit: &Anchor, cancel: &Cancel) -> Result<Calls, String> {
        let Some(name) = unit.symbol.clone() else { return Ok(Calls::default()) };
        let text = self.text_of(&unit.file)?;
        let line = text.lines().enumerate().skip(unit.start.saturating_sub(1) as usize).take((unit.end + 1).saturating_sub(unit.start) as usize)
            .find(|(_, l)| word_in(l, &name).is_some()).map_or(unit.start, |(n, _)| n as u32 + 1);
        let Answer::CallSites { calls, unread, .. } = self.call_sites(&Place { file: unit.file.clone(), line, symbol: name }, cancel)? else { return Ok(Calls::default()) };
        let calls = calls.into_iter().map(|c| c.passed.into_iter().map(|p| (p.parameter, p.text)).collect()).collect();
        Ok(Calls { calls, unread })
    }

    /// The Cases to propose for `unit`.
    pub(crate) fn propose_cases(&self, unit: &Anchor, cancel: &Cancel) -> Result<Proposed, String> {
        let (language, mut syntax) = self.unit_syntax(unit, cancel)?;
        // A route's handler takes a request: what its branches test are the values it reads from it.
        if unit.symbol.is_none() {
            for branch in &syntax.branches {
                if !syntax.parameters.iter().any(|p| p.name == branch.subject) { syntax.parameters.push(cases::Typed { name: branch.subject.clone(), ty: None, choices: Vec::new() }); }
            }
        }
        let variants = self.variants(language, unit, &syntax.parameters, cancel);
        let calls = self.calls(unit, cancel).unwrap_or_default();
        if cancel.is_cancelled() { return Err(cancelled()); }
        let proposals = sketch::propose(&syntax, &variants, &calls, language == Language::Bash);
        let read = match calls.calls.len() { _ if unit.symbol.is_none() => "it has no name to find calls by".to_owned(), 1 => "1 call read".to_owned(), n => format!("{n} calls read") };
        let note = if calls.unread > 0 { format!("{read} · {} references not read", calls.unread) } else { read };
        Ok(Proposed { subjects: syntax.parameters.into_iter().map(|p| p.name).collect(), proposals, note, unit: None })
    }

    /// The states to propose for the class `unit`: its fields (those declared with a type, then those its code only
    /// assigns), each with the values its declaration lists, its branches test or its code assigns, and how many
    /// assignments set each.
    pub(crate) fn propose_states(&self, unit: &Anchor, cancel: &Cancel) -> Result<Proposed, String> {
        let (language, class) = self.class_syntax(unit, cancel)?;
        let mut fields = class.fields;
        for (name, _) in &class.writes {
            if !fields.iter().any(|f| f.name == *name) { fields.push(cases::Typed { name: name.clone(), ty: None, choices: Vec::new() }); }
        }
        let variants = self.variants(language, unit, &fields, cancel);
        if cancel.is_cancelled() { return Err(cancelled()); }
        let calls = Calls { calls: class.writes.iter().map(|(field, value)| vec![(field.clone(), value.text.clone())]).collect(), unread: 0 };
        let syntax = cases::Unit { parameters: fields, branches: class.branches };
        let proposals = sketch::propose(&syntax, &variants, &calls, language == Language::Bash);
        let note = match class.writes.len() { 1 => "1 write read".to_owned(), n => format!("{n} writes read") };
        let read = Anchor { start: class.lines.0 + 1, end: class.lines.1 + 1, ..unit.clone() };
        let unit = (read.start != unit.start || read.end != unit.end).then_some(read);
        Ok(Proposed { subjects: syntax.parameters.into_iter().map(|p| p.name).collect(), proposals, note, unit })
    }

    /// The unit's lines that cannot run for `case`, from the branches that test its subject: the method's, or every
    /// method's of a class.
    pub(crate) fn proven_lines(&self, unit: &Anchor, scope: Scope, case: &Case, cancel: &Cancel) -> Vec<Lines> {
        let (language, branches) = match scope {
            Scope::Method => match self.unit_syntax(unit, cancel) { Ok((language, syntax)) => (language, syntax.branches), Err(_) => return Vec::new() },
            Scope::Class => match self.class_syntax(unit, cancel) { Ok((language, class)) => (language, class.branches), Err(_) => return Vec::new() },
        };
        sketch::proven(&branches, &case.subject, &case.value, language == Language::Bash)
    }
}
