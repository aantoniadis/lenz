//! A new name for a model, seed, snapshot, source's table, macro, text block, column, or a name of one query, everywhere the
//! project's files write the old one. What only the warehouse or another package has the name of is refused, with the reason.
use std::path::{Path, PathBuf};

use super::{Mention, Of, Project, Target, What, builtin, columns::{Columns, Found}, graph::Id};

/// One name to write in a file in place of `was`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit { pub at: Target, pub was: String, pub text: String }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Renaming {
    pub title: String,
    pub edits: Vec<Edit>,
    /// Files that are named after it.
    pub moves: Vec<(PathBuf, PathBuf)>,
    pub notes: Vec<String>,
}

type Text<'a> = &'a dyn Fn(&Path) -> Option<String>;

/// Macros that dbt calls by their names.
const CALLED: &[&str] = &["generate_schema_name", "generate_database_name", "generate_alias_name", "ref", "source", "config"];

fn plain(name: &str) -> bool { name.chars().all(|c| c == '_' || c.is_alphanumeric()) && !name.starts_with(|c: char| c.is_ascii_digit()) && !name.is_empty() }

struct Edits<'a> { project: &'a Project, text: Text<'a>, texts: Vec<(PathBuf, Vec<String>)>, out: Renaming, others: usize }

impl Edits<'_> {
    /// What is written at `at`.
    fn was(&mut self, at: &Target) -> Option<String> {
        if !self.texts.iter().any(|(p, _)| *p == at.path) { self.texts.push((at.path.clone(), (self.text)(&at.path)?.split('\n').map(str::to_owned).collect())); }
        self.texts.iter().find(|(p, _)| *p == at.path)?.1.get(at.place.line as usize)?.get(at.place.start as usize..at.place.end as usize).map(str::to_owned)
    }
    /// Writes what `text` makes of the old name there; a file of an installed package stays.
    fn write(&mut self, at: Target, text: impl FnOnce(&str) -> String) -> Result<(), String> {
        if self.project.package_of(&at.path) != 0 { self.others += 1; return Ok(()); }
        if self.out.edits.iter().any(|e| e.at == at) { return Ok(()); }
        let was = self.was(&at).ok_or_else(|| format!("{} changed: ask again", at.path.display()))?;
        let text = text(&was);
        self.out.edits.push(Edit { at, was, text });
        Ok(())
    }
    fn done(mut self) -> Renaming {
        if self.others > 0 { self.out.notes.push(format!("{} in installed packages keep the old name.", if self.others == 1 { "One place".to_owned() } else { format!("{} places", self.others) })); }
        self.out.edits.sort_by(|a, b| (&a.at.path, a.at.place).cmp(&(&b.at.path, b.at.place)));
        self.out
    }
}

/// The column, common table expression or alias `found`, as `to`. `Err`: why not.
pub(crate) fn column(project: &Project, columns: &Columns, text: Text, found: &Found, to: &str) -> Result<Renaming, String> {
    if !plain(to) { return Err(format!("{to} is not a plain SQL name: use letters, digits and _")); }
    let elsewhere = |at: &Target| match &found.root {
        _ if project.package_of(&at.path) != 0 => Some(format!("{} belongs to an installed package", found.name)),
        Some(root) if matches!(root.id, Id::Source { .. }) => Some(format!("{} is a column of a source, which dbt does not make: give it a new name with \"as\" in the model that reads it", found.name)),
        Some(_) if super::yaml_file(&at.path) => Some(format!("Lenz knows the column {} only from YAML, not where it is made", found.name)),
        _ => None,
    };
    // Where a column of a source gets into a model, that model's own column can have another name.
    let own;
    let mut found = found;
    if let Some(why) = elsewhere(found.defined()) {
        let Some(root) = found.gives.clone().filter(|_| found.passed) else { return Err(why) };
        own = Found { name: found.name.clone(), leads: Vec::new(), root: Some(root), written: found.written.clone(), passed: false, roots: found.roots.clone(), relation: None, gives: None };
        found = &own;
    }
    let defined = found.defined().clone();
    if found.name.eq_ignore_ascii_case(to) && found.name == to { return Err("It has that name already".into()); }
    let mut edits = Edits { project, text, texts: Vec::new(), out: Renaming { title: format!("Rename {} {} to {to}", if found.relation.is_some() { "the name" } else { "the column" }, found.name), ..Renaming::default() }, others: 0 };
    match &found.root {
        Some(root) => if !found.name.eq_ignore_ascii_case(to) && columns.of(&root.id).0.iter().any(|c| c.eq_ignore_ascii_case(to)) { return Err(format!("There is a column {to} already")); },
        None => if text(&defined.path).is_some_and(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w.eq_ignore_ascii_case(to))) && !found.name.eq_ignore_ascii_case(to) { return Err(format!("{to} is written in this file already")); },
    }
    let bare = columns.bare(&defined);
    for m in columns.usages(found).ok_or("Cancelled")? {
        if m.shared && found.relation.is_none() { return Err(format!("{} joins on it with \"using\", which needs the same name on both sides: write that join with \"on\" first", m.target.path.file_name().unwrap_or_default().to_string_lossy())); }
        let (is_made, names) = (m.target == defined, m.names);
        edits.write(m.target, |was| {
            let old = super::columns::bare(was);
            let new = was.replacen(old, to, 1);
            // What reads that query's column still finds it under its name.
            if is_made { if bare { format!("{was} as {new}") } else { new } } else if names { format!("{new} as {was}") } else { new }
        })?;
    }
    if found.root.is_some() {
        let unread = columns.unread(found);
        if !unread.is_empty() { edits.out.notes.push(format!("Lenz cannot read the SQL of {}, which writes this name too: look there yourself.", listed(&unread))); }
        edits.out.notes.push("Names that a macro makes are not seen.".into());
    }
    Ok(edits.done())
}

fn listed(paths: &[PathBuf]) -> String {
    let names: Vec<_> = paths.iter().take(5).map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    if paths.len() > names.len() { format!("{} and {} more", names.join(", "), paths.len() - names.len()) } else { names.join(", ") }
}

/// What `mention`, read in `file`, names, as `to`. `Err`: why not.
pub(crate) fn named(project: &Project, text: Text, mention: &Mention, file: &Path, to: &str, current: &dyn Fn() -> bool) -> Result<Renaming, String> {
    if !plain(to) { return Err(format!("{to} is not a name for dbt: use letters, digits and _")); }
    let old = match mention { Mention::Ref { name, .. } | Mention::Macro { name, .. } | Mention::Dispatch { name, .. } | Mention::Doc { name, .. } => name.clone(), Mention::Source { table, .. } => table.clone() };
    // `default__cents` is `cents` for one warehouse.
    let general = matches!(mention, Mention::Macro { .. }).then(|| builtin::general(&old)).flatten().map(str::to_owned);
    let (old, to) = match general {
        Some(general) => { let warehouse = old.get(..old.len() - general.len()).unwrap_or_default().to_owned(); (general, to.strip_prefix(&warehouse).unwrap_or(to).to_owned()) }
        None => (old, to.to_owned()),
    };
    if old == to { return Err("It has that name already".into()); }
    let mut edits = Edits { project, text, texts: Vec::new(), out: Renaming::default(), others: 0 };
    let ours = |path: &Path| project.package_of(path) == 0;
    let found = project.definitions(mention, file);
    if found.is_empty() { return Err(format!("{} is not in this dbt project's files", mention.label())); }
    if !found.iter().any(|t| ours(&t.path)) { return Err(format!("{old} belongs to an installed package")); }
    let warehouses = |name: &str| name == old || builtin::general(name) == Some(&old);
    let what = match mention {
        Mention::Ref { .. } => {
            let nodes: Vec<_> = project.nodes.iter().filter(|n| n.package == 0 && n.name == old).collect();
            let Some(first) = nodes.first() else { return Err(format!("{old} belongs to an installed package")) };
            if project.nodes.iter().any(|n| n.package == 0 && n.name == to) { return Err(format!("There is a model, seed or snapshot {to} already")); }
            let what = first.what;
            for n in &nodes {
                if n.what == What::Snapshot { edits.write(Target { path: n.path.clone(), place: n.place }, |_| to.clone())?; continue; }
                let (stem, extension) = (n.path.file_stem().unwrap_or_default().to_string_lossy(), n.path.extension().unwrap_or_default().to_string_lossy());
                let version = n.version.as_ref().map(|v| (format!("{old}_v{v}"), format!("{to}_v{v}")));
                let name = if *stem == *old { Some(to.clone()) } else { version.filter(|(was, _)| **was == *stem).map(|(_, new)| new) };
                if let Some(name) = name { edits.out.moves.push((n.path.clone(), n.path.with_file_name(format!("{name}.{extension}")))); }
            }
            if let Some((_, to)) = edits.out.moves.iter().find(|(_, to)| to.exists()) { return Err(format!("{} exists already", to.display())); }
            for (_, path, facts) in project.files.iter().filter(|(package, ..)| *package == 0) {
                for place in facts.properties.iter().filter(|p| p.name == old && p.of == Of::Node(what)).map(|p| p.place).chain(facts.unit_tested.iter().filter(|(of, _)| *of == old).map(|(_, p)| *p)) {
                    edits.write(Target { path: path.clone(), place }, |_| to.clone())?;
                }
            }
            for file in [super::PROJECT_FILE, "selectors.yml"] {
                let path = project.packages.first().map(|p| p.root.join(file)).unwrap_or_default();
                if text(&path).is_some_and(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == old)) { edits.out.notes.push(format!("{file} writes {old} too: look there yourself.")); }
            }
            edits.out.notes.push("The warehouse keeps the old table until you drop it.".into());
            what.label()
        }
        Mention::Source { source, .. } => {
            let of = Of::Table { source: source.clone() };
            if project.property(&of, &to, None).is_some() { return Err(format!("There is a source {source}.{to} already")); }
            let Some((_, path, property)) = project.property(&of, &old, Some(0)) else { return Err(format!("{old} belongs to an installed package")) };
            let at = Target { path: path.to_owned(), place: property.place };
            if property.identified { edits.write(at, |_| to.clone())?; } else {
                // The table is still called that in the warehouse.
                let line = text(path).and_then(|t| t.split('\n').nth(at.place.line as usize).map(str::to_owned)).unwrap_or_default();
                let key = line.get(..at.place.start as usize).unwrap_or_default();
                let lead = key.trim_end_matches(['"', '\'', ' ']);
                let end = line.get(at.place.end as usize..).unwrap_or_default();
                let Some(before) = lead.strip_suffix("name:").filter(|b| b.chars().all(|c| c == ' ' || c == '-') && end.trim_matches(['"', '\'', ' ', '\r']).is_empty()) else { return Err(format!("Give {old} an \"identifier\" in the YAML first: the warehouse still calls it that")) };
                let (quote, indent) = (key.get(lead.len()..).unwrap_or_default().trim(), " ".repeat(before.len()));
                // The name's own closing quote follows.
                edits.write(at, |was| format!("{to}{quote}\n{indent}identifier: {quote}{was}"))?;
            }
            "source"
        }
        Mention::Macro { .. } | Mention::Dispatch { .. } => {
            if old.starts_with("test_") { return Err("A generic test is used by name in YAML, which Lenz does not follow".into()); }
            if CALLED.contains(&old.as_str()) || builtin::MACROS.iter().any(|(name, ..)| *name == old) { return Err(format!("dbt itself calls {old} by this name")); }
            if project.macros.iter().any(|m| m.package == 0 && m.declared.name == to) { return Err(format!("There is a macro {to} already")); }
            let write = |edits: &mut Edits, at: Target| edits.write(at, |was| match was.strip_suffix(old.as_str()) { Some(before) => format!("{before}{to}"), None => to.clone() });
            for m in project.macros.iter().filter(|m| m.package == 0 && !m.declared.snapshot && warehouses(&m.declared.name)) { write(&mut edits, Target { path: m.path.clone(), place: m.declared.place })?; }
            for (_, path, facts) in project.files.iter().filter(|(package, ..)| *package == 0) {
                for p in facts.properties.iter().filter(|p| p.of == Of::Macro && warehouses(&p.name)) { write(&mut edits, Target { path: path.clone(), place: p.place })?; }
            }
            "macro"
        }
        Mention::Doc { .. } => {
            if project.files.iter().any(|(package, _, f)| *package == 0 && f.docs.iter().any(|d| d.name == to)) { return Err(format!("There is a text block {to} already")); }
            for at in found.iter().filter(|t| ours(&t.path)) { edits.write(at.clone(), |_| to.clone())?; }
            "text block"
        }
    };
    // A macro and the ones for each warehouse that it hands over to have one name.
    let also = match mention {
        Mention::Macro { .. } | Mention::Dispatch { .. } => vec![Mention::Macro { package: None, name: old.clone() }, Mention::Dispatch { package: None, name: old.clone() }],
        _ => Vec::new(),
    };
    let mut places = Vec::new();
    for mention in std::iter::once(mention).chain(&also) { places.extend(project.usages(mention, file, current).ok_or("Cancelled")?); }
    for at in places {
        edits.write(at, |was| match was.strip_suffix(old.as_str()) { Some(before) => format!("{before}{to}"), None => to.clone() })?;
    }
    if project.limited { edits.out.notes.push("Not every file was read: the project has too many.".into()); }
    edits.out.title = format!("Rename the {what} {old} to {to}");
    Ok(edits.done())
}
