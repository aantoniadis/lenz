//! What a view compares, named for people: `main ~ feature/x`, `v0.1.0 (a1b2c3d)`, `#12 Title`. Both frontends.

use crate::changeset::Spec;
use crate::history::{RefKind, Refs};
use crate::repo::Stash;

/// git's empty tree (SHA-1): the left Side of a root commit.
// ponytail: SHA-256 repositories title a root commit as "<empty> ~ <commit>"; read history::empty_tree if that matters.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Debug, Clone, PartialEq)]
pub struct SelectionTitle {
    /// What the header and window title show.
    pub text: String,
    /// The full revisions, for a tooltip.
    pub detail: String,
}

/// The title of a comparison: revisions by their names, two folders or files by theirs; `None` for nothing open.
pub fn title(spec: &Spec, refs: Option<&Refs>, stashes: &[Stash], pr: Option<(u64, &str)>) -> Option<SelectionTitle> {
    if let Spec::Plain { left, right } = spec {
        let base = |p: &std::path::Path| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
        return Some(SelectionTitle { text: format!("{} ⟷ {}", base(left), base(right)), detail: format!("{} ⟷ {}", left.display(), right.display()) });
    }
    let Spec::Git { cached, revs, .. } = spec else { return None };
    let detail = revs.join(" ");
    let done = |text: String| Some(SelectionTitle { text, detail: detail.clone() });
    if let Some((number, name)) = pr { return done(format!("#{number} {name}")); }
    let name = |rev: &str| name(rev, refs);
    match revs.as_slice() {
        [] if *cached => done("HEAD ~ Index".into()),
        [only] if only == "HEAD" => done("HEAD ~ Working tree".into()),
        [only] => match (only.split_once("..."), only.strip_suffix("^1")) {
            (Some((a, b)), _) => done(format!("{} ... {}", name(a), name(b))),
            // a range from a commit up to the working tree
            (None, Some(older)) => done(format!("{} .. Working tree", name(older))),
            (None, None) => done(format!("{} ~ Working tree", name(only))),
        },
        [left, right] => {
            if let Some(s) = stashes.iter().find(|s| &s.sha == right && *left == format!("{right}^1")) {
                return done(format!("stash@{{{}}}", s.index));
            }
            if left == EMPTY_TREE { return done(one(right, refs)); }
            if let Some(parent) = left.strip_prefix(right.as_str()).and_then(|p| p.strip_prefix('^')) {
                return done(if parent == "1" { one(right, refs) } else { format!("{} (vs ^{parent})", one(right, refs)) });
            }
            match left.strip_suffix("^1") {
                Some(older) => done(format!("{} .. {}", name(older), name(right))),
                None => done(format!("{} ~ {}", name(left), name(right))),
            }
        }
        _ => None,
    }
}

/// What a comparison's two sides are called, for its header; `None` for two folders or files, which go by their paths.
pub fn sides(spec: &Spec, refs: Option<&Refs>) -> Option<[String; 2]> {
    let Spec::Git { cached, revs, .. } = spec else { return None };
    let name = |rev: &str| if rev == "HEAD" { "HEAD".to_string() } else { name(rev, refs) };
    let older = |rev: &str| match rev.strip_suffix("^1") { Some(newer) => format!("before {}", name(newer)), None if rev == EMPTY_TREE => "nothing".into(), None => name(rev) };
    Some(match revs.as_slice() {
        [] if *cached => ["HEAD".into(), "Index".into()],
        [] => ["Index".into(), "Working tree".into()],
        [only] => match (only.split_once("..."), only.split_once("..")) {
            (Some((a, b)), _) => [format!("{} (split point)", name(a)), name(b)],
            (None, Some((a, b))) => [name(a), name(b)],
            (None, None) => [older(only), if *cached { "Index".into() } else { "Working tree".into() }],
        },
        [left, right] => [older(left), name(right)],
        _ => return None,
    })
}

/// What a [`Place`]'s second part names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark { Branch, Commit, PullRequest, Folders }

/// What a comparison window looks at, for the start of its top bar: a project or the two things compared, then the
/// branch, the selection or the folders, and the full revisions or paths.
#[derive(Debug, Clone, PartialEq)]
pub struct Place { pub name: String, pub detail: Option<(Mark, String)>, pub tip: String }

/// The interface font has no `⟷`, and looking for one loads the installed fonts: a word joins the sides.
fn worded(title: String) -> String { title.replace(" ⟷ ", " and ") }

/// The selection the top bar names; local changes go by their branch.
pub fn selected(spec: &Spec, repo: Option<&crate::repository_session::RepositorySession>) -> Option<SelectionTitle> {
    let local = matches!(spec, Spec::Git { revs, cached: false, .. } if revs.len() == 1 && revs[0] == "HEAD");
    repo.filter(|r| !local || r.pr.is_some())?.selection_title()
}

pub fn place(spec: &Spec, repo: Option<&crate::repository_session::RepositorySession>) -> Place {
    if let Some(r) = repo {
        let root = &r.picker.root;
        let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        if let Some(t) = selected(spec, repo) {
            return Place { name, detail: Some((if r.pr.is_some() { Mark::PullRequest } else { Mark::Commit }, worded(t.text))), tip: worded(t.detail) };
        }
        let branch = (!r.picker.title_branch.is_empty()).then(|| (Mark::Branch, r.picker.title_branch.clone()));
        return Place { name, detail: branch, tip: root.display().to_string() };
    }
    // two versions of one file: its name, then where each is
    if let Spec::Plain { left, right } = spec && let (Some(name), true) = (right.file_name(), left.file_name() == right.file_name()) {
        let dir = |p: &std::path::Path| p.parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| ".".to_string(), |d| d.display().to_string());
        return Place { name: name.to_string_lossy().into_owned(), detail: Some((Mark::Folders, format!("{} and {}", dir(left), dir(right)))), tip: format!("{} and {}", left.display(), right.display()) };
    }
    title(spec, None, &[], None).map_or_else(|| Place { name: "Lenz Diff".into(), detail: None, tip: String::new() }, |t| Place { name: worded(t.text), detail: None, tip: worded(t.detail) })
}

fn is_id(rev: &str) -> bool { rev.len() >= 7 && rev.bytes().all(|b| b.is_ascii_hexdigit()) }
fn short(rev: &str) -> &str { rev.get(..7).unwrap_or(rev) }

/// A commit's best ref name: the current branch, a branch, a remote branch, then a tag.
fn ref_name<'a>(id: &str, refs: Option<&'a Refs>) -> Option<&'a str> {
    let rank = |kind: RefKind, current: bool| match (kind, current) {
        (RefKind::Branch, true) => 0, (RefKind::Branch, false) => 1, (RefKind::Remote, _) => 2, (RefKind::Tag, _) => 3, (RefKind::Head, _) => 9,
    };
    refs?.at(id).iter().filter(|r| r.kind != RefKind::Head).min_by_key(|r| rank(r.kind, r.current)).map(|r| r.name.as_str())
}

/// One side of a comparison: a ref name, or a commit's best name, or its short SHA.
fn name(rev: &str, refs: Option<&Refs>) -> String {
    // a compare against HEAD names the branch HEAD is on
    if rev == "HEAD" && let Some(head) = refs.and_then(Refs::head) { return ref_name(head, refs).unwrap_or(short(head)).to_string(); }
    if is_id(rev) { return ref_name(rev, refs).unwrap_or(short(rev)).to_string(); }
    ["refs/heads/", "refs/remotes/", "refs/tags/"].iter().find_map(|p| rev.strip_prefix(p)).unwrap_or(rev).to_string()
}

/// A single commit: `main (a1b2c3d)` when named, else `a1b2c3d`.
fn one(rev: &str, refs: Option<&Refs>) -> String {
    if !is_id(rev) { return name(rev, refs); }
    match ref_name(rev, refs) { Some(n) => format!("{n} ({})", short(rev)), None => short(rev).to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changeset::Spec;
    use crate::history::{Ref, RefKind, Refs};
    use crate::repo::Stash;

    const A: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
    const B: &str = "e4f5a6b7c8d90123456789abcdef0123456789ab";

    fn git(revs: &[&str]) -> Spec { Spec::Git { cached: false, revs: revs.iter().map(|r| r.to_string()).collect(), paths: Vec::new(), untracked: false } }
    fn refs() -> Refs {
        let r = |kind, name: &str, current| Ref { kind, name: name.into(), current };
        Refs::from_map([
            (A.to_string(), vec![r(RefKind::Head, "HEAD", false), r(RefKind::Remote, "origin/main", false), r(RefKind::Branch, "main", true), r(RefKind::Tag, "v0.1.0", false)]),
            (B.to_string(), vec![r(RefKind::Tag, "v0.2.0", false)]),
        ].into_iter().collect())
    }
    fn text(spec: &Spec) -> String { title(spec, Some(&refs()), &[], None).unwrap().text }

    #[test]
    fn a_header_names_both_sides() {
        let sides = |spec: &Spec| super::sides(spec, Some(&refs())).map(|s| s.join(" | "));
        assert_eq!(sides(&git(&["HEAD"])).as_deref(), Some("HEAD | Working tree"));
        assert_eq!(sides(&Spec::Git { cached: true, revs: Vec::new(), paths: Vec::new(), untracked: false }).as_deref(), Some("HEAD | Index"));
        assert_eq!(sides(&git(&[])).as_deref(), Some("Index | Working tree"));
        assert_eq!(sides(&git(&[&format!("{A}^1"), A])).as_deref(), Some("before main | main"));
        assert_eq!(sides(&git(&[EMPTY_TREE, B])).as_deref(), Some("nothing | v0.2.0"));
        assert_eq!(sides(&git(&["main...v0.2.0"])).as_deref(), Some("main (split point) | v0.2.0"));
        assert_eq!(sides(&Spec::Plain { left: "old".into(), right: "new".into() }), None);
    }

    #[test]
    fn one_commit_prefers_the_current_branch_then_shows_its_sha() {
        assert_eq!(text(&git(&[&format!("{A}^1"), A])), "main (a1b2c3d)");
        assert_eq!(text(&git(&[&format!("{B}^1"), B])), "v0.2.0 (e4f5a6b)");
    }

    #[test]
    fn unnamed_commit_is_its_short_sha_and_other_parent_is_marked() {
        let c = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(text(&git(&[&format!("{c}^1"), c])), "0123456");
        assert_eq!(text(&git(&[&format!("{c}^2"), c])), "0123456 (vs ^2)");
    }

    #[test]
    fn root_commit_against_the_empty_tree_is_one_commit() {
        assert_eq!(text(&git(&[EMPTY_TREE, B])), "v0.2.0 (e4f5a6b)");
    }

    #[test]
    fn two_commits_range_and_branch_compare() {
        assert_eq!(text(&git(&[A, B])), "main ~ v0.2.0");
        assert_eq!(text(&git(&[&format!("{A}^1"), B])), "main .. v0.2.0");
        assert_eq!(text(&git(&["main", "refs/heads/feature/x"])), "main ~ feature/x");
        assert_eq!(text(&git(&["main...refs/heads/feature/x"])), "main ... feature/x");
    }

    #[test]
    fn compare_with_head_names_its_branch() {
        assert_eq!(text(&git(&["HEAD", "refs/heads/feature/x"])), "main ~ feature/x");
        assert_eq!(text(&git(&["HEAD...refs/heads/feature/x"])), "main ... feature/x");
        assert_eq!(title(&git(&["HEAD", "refs/heads/feature/x"]), None, &[], None).unwrap().text, "HEAD ~ feature/x", "refs not loaded");
    }

    #[test]
    fn range_up_to_the_working_tree_names_its_oldest_commit() {
        assert_eq!(text(&git(&[&format!("{B}^1")])), "v0.2.0 .. Working tree");
    }

    #[test]
    fn local_changes_index_and_working_tree() {
        assert_eq!(text(&crate::repository_session::local_spec()), "HEAD ~ Working tree");
        assert_eq!(text(&crate::repository_session::index_spec()), "HEAD ~ Index");
        assert_eq!(text(&git(&[A])), "main ~ Working tree");
    }

    #[test]
    fn stash_and_pull_request() {
        let stash = Stash { index: 0, sha: B.into(), message: "WIP on main".into(), date: 0 };
        assert_eq!(title(&git(&[&format!("{B}^1"), B]), Some(&refs()), &[stash], None).unwrap().text, "stash@{0}");
        assert_eq!(title(&git(&[A, B]), Some(&refs()), &[], Some((12, "Limit request body size"))).unwrap().text, "#12 Limit request body size");
    }

    #[test]
    fn refs_not_loaded_falls_back_to_short_shas() {
        let t = title(&git(&[&format!("{A}^1"), A]), None, &[], None).unwrap();
        assert_eq!(t.text, "a1b2c3d");
        assert_eq!(t.detail, format!("{A}^1 {A}"));
    }

    #[test]
    fn plain_files_and_empty_have_no_title() {
        assert_eq!(title(&Spec::Plain { left: "x/a".into(), right: "/y/b".into() }, None, &[], None).map(|t| t.text).as_deref(), Some("a ⟷ b"));
        assert_eq!(title(&Spec::Empty, None, &[], None), None);
    }
}
