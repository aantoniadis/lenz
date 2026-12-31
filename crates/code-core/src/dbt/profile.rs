//! The targets a dbt project can run on, from its `profiles.yml`. Only names and the kinds of warehouse are kept: the file
//! holds passwords, which stay there for dbt to read.
use std::path::{Path, PathBuf};

use lenz_content::yaml::{self, Node as Yaml};

use super::{MAX_FILE_BYTES, PROJECT_FILE};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Output { pub name: String, /** `duckdb`, `redshift`. */ pub kind: String }

/// The profile a project names, and the folder of the `profiles.yml` it is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Profile { pub dir: PathBuf, pub outputs: Vec<Output>, /** The one that runs when none is asked for. */ pub default: Option<String> }

impl Profile {
    /// `name` with its kind of warehouse: `dev (duckdb)`.
    pub fn shown(&self, name: &str) -> String {
        match self.outputs.iter().find(|o| o.name == name).filter(|o| !o.kind.is_empty()) { Some(o) => format!("{name} ({})", o.kind), None => name.to_owned() }
    }

    /// The profile of the project at `root`, with the variables that `var` gives, looked for where every dbt version does.
    /// `Err`: why there is none.
    pub fn read(root: &Path, var: &dyn Fn(&str) -> Option<String>) -> Result<Profile, String> {
        let project = file(&root.join(PROJECT_FILE)).ok_or_else(|| format!("{PROJECT_FILE} cannot be read"))?;
        let name = project.get("profile").and_then(Yaml::text).and_then(|t| rendered(t, var)).ok_or_else(|| format!("{PROJECT_FILE} names no profile"))?;
        let said = ["DBT_ENGINE_PROFILES_DIR", "DBT_PROFILES_DIR"].iter().find_map(|v| var(v)).filter(|d| !d.is_empty()).map(|d| root.join(d));
        let home = var("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".dbt"));
        let dir = said.into_iter().chain([root.to_owned()]).chain(home).find(|d| d.join(FILE).is_file()).ok_or_else(|| format!("there is no {FILE} in the project or in ~/.dbt"))?;
        let profiles = file(&dir.join(FILE)).ok_or_else(|| format!("{} cannot be read", dir.join(FILE).display()))?;
        let profile = profiles.get(&name).ok_or_else(|| format!("{} has no profile “{name}”", dir.join(FILE).display()))?;
        let outputs = match profile.get("outputs") {
            Some(Yaml::Map(outputs)) => outputs.iter().map(|(name, o)| Output { name: name.text.clone(), kind: o.get("type").and_then(Yaml::text).and_then(|t| rendered(t, var)).unwrap_or_default() }).collect(),
            _ => Vec::new(),
        };
        let default = match profile.get("target").and_then(Yaml::text) {
            Some(text) => rendered(text, var),
            // What dbt takes when the profile does not say.
            None => Some("default".to_owned()),
        };
        Ok(Profile { dir, outputs, default })
    }
}

const FILE: &str = "profiles.yml";

fn file(path: &Path) -> Option<Yaml> {
    if std::fs::metadata(path).ok().filter(|m| m.is_file())?.len() > MAX_FILE_BYTES { return None; }
    Some(yaml::read(&std::fs::read_to_string(path).ok()?))
}

/// `text`, which may be one `{{ env_var('NAME', 'default') }}`; `None` for what only dbt can work out.
fn rendered(text: &str, var: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let text = text.trim();
    if !text.contains("{{") && !text.contains("{%") { return Some(text.to_owned()); }
    let call = text.strip_prefix("{{")?.strip_suffix("}}")?.trim().strip_prefix("env_var")?.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut strings = call.split(',').map(|s| { let s = s.trim(); s.strip_prefix(['\'', '"'])?.strip_suffix(['\'', '"']).filter(|s| !s.contains(['\'', '"'])) });
    let (name, or) = (strings.next()??, strings.next());
    if strings.next().is_some() { return None; }
    match (var(name), or) { (Some(value), _) => Some(value), (None, Some(or)) => or.map(str::to_owned), (None, None) => None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_found_where_dbt_finds_it() {
        let d = tempfile::tempdir().unwrap();
        let put = |file: &str, text: &str| { let p = d.path().join(file); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); };
        let read = |vars: &[(&str, &str)]| {
            let home = d.path().join("home").to_string_lossy().into_owned();
            Profile::read(&d.path().join("shop"), &|v| vars.iter().find(|(n, _)| *n == v).map(|(_, t)| (*t).to_owned()).or_else(|| (v == "HOME").then(|| home.clone())))
        };
        put("shop/dbt_project.yml", "name: shop\nprofile: \"{{ env_var('PROFILE', 'shop') }}\"\n");
        assert_eq!(read(&[]).unwrap_err(), "there is no profiles.yml in the project or in ~/.dbt");
        put("home/.dbt/profiles.yml", "shop:\n  target: dev\n  outputs:\n    dev: {type: redshift, password: secret}\n    prod: {type: \"{{ env_var('KIND') }}\"}\n");
        let p = read(&[]).unwrap();
        assert_eq!((p.shown("dev").as_str(), p.shown("prod").as_str(), p.default.as_deref()), ("dev (redshift)", "prod", Some("dev")));
        assert!(!format!("{p:?}").contains("secret"));
        put("shop/profiles.yml", "shop:\n  target: \"{{ env_var('T') }}\"\n  outputs: {a: {type: duckdb}}\nother:\n  outputs: {default: {type: postgres}}\n");
        assert_eq!(read(&[]).unwrap().default, None, "only dbt knows");
        assert_eq!(read(&[("T", "a")]).unwrap().default.as_deref(), Some("a"));
        assert_eq!(read(&[("PROFILE", "other")]).unwrap().default.as_deref(), Some("default"));
        assert!(read(&[("PROFILE", "none")]).unwrap_err().ends_with("has no profile “none”"));
        put("ci/profiles.yml", "shop: {target: ci, outputs: {ci: {type: postgres}}}\n");
        assert_eq!(read(&[("DBT_PROFILES_DIR", "../ci")]).unwrap().default.as_deref(), Some("ci"));
    }
}
