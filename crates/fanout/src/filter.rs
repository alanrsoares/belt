//! Turborepo-style package filters for `--filter`.
//!
//! Supported grammar (a subset of Turborepo's):
//!
//! | filter         | selects                                              |
//! |----------------|------------------------------------------------------|
//! | `name` / glob  | packages whose name matches (`*` wildcards)          |
//! | `[ref]`        | packages with files changed since `ref`              |
//! | `...X`         | `X` plus every package that depends on it            |
//! | `X...`         | `X` plus every package it depends on                 |
//! | `...X...`      | both                                                 |

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use crate::scm;
use crate::workspace::{glob_match, WorkspacePkg};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// Package name or `*` glob.
    Name(String),
    /// Packages with files changed since this git ref.
    Changed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub selector: Selector,
    /// `...X`: add downstream dependents.
    pub dependents: bool,
    /// `X...`: add upstream dependencies.
    pub dependencies: bool,
}

/// Renders back to the filter syntax, e.g. `...[main]`.
impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = if self.dependents { "..." } else { "" };
        let suffix = if self.dependencies { "..." } else { "" };
        match &self.selector {
            Selector::Name(name) => write!(f, "{prefix}{name}{suffix}"),
            Selector::Changed(git_ref) => write!(f, "{prefix}[{git_ref}]{suffix}"),
        }
    }
}

pub fn parse(raw: &str) -> Result<Filter, String> {
    let trimmed = raw.trim();
    let (dependents, rest) = match trimmed.strip_prefix("...") {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    let (dependencies, core) = match rest.strip_suffix("...") {
        Some(core) => (true, core),
        None => (false, rest),
    };

    let selector = match core.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Some("") => {
            return Err(format!("empty git ref in filter '{raw}'"));
        }
        Some(git_ref) => Selector::Changed(git_ref.to_string()),
        None if core.is_empty() => return Err(format!("empty filter '{raw}'")),
        None => Selector::Name(core.to_string()),
    };

    Ok(Filter {
        selector,
        dependents,
        dependencies,
    })
}

/// Names of the packages `filter` selects.
pub fn select(
    filter: &Filter,
    pkgs: &[WorkspacePkg],
    root_dir: &Path,
) -> Result<HashSet<String>, String> {
    let base: HashSet<String> = match &filter.selector {
        Selector::Name(pattern) => pkgs
            .iter()
            .filter(|p| glob_match(pattern, &p.name))
            .map(|p| p.name.clone())
            .collect(),
        Selector::Changed(git_ref) => {
            let changed = scm::find_changed_files(root_dir, git_ref)?;
            scm::resolve_affected_packages(pkgs, &changed, root_dir, false)
                .into_iter()
                .collect()
        }
    };
    Ok(expand(filter, pkgs, &base))
}

/// Adds the dependent/dependency closures the filter asks for to `base`.
fn expand(filter: &Filter, pkgs: &[WorkspacePkg], base: &HashSet<String>) -> HashSet<String> {
    let mut selected = base.clone();
    if filter.dependents {
        selected.extend(closure(base, &reverse_edges(pkgs)));
    }
    if filter.dependencies {
        selected.extend(closure(base, &forward_edges(pkgs)));
    }
    selected
}

type Edges<'a> = HashMap<&'a str, Vec<&'a str>>;

/// package -> packages it depends on.
pub(crate) fn forward_edges(pkgs: &[WorkspacePkg]) -> Edges<'_> {
    pkgs.iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.internal_deps.iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

/// package -> packages that depend on it.
fn reverse_edges(pkgs: &[WorkspacePkg]) -> Edges<'_> {
    let mut edges: Edges<'_> = HashMap::new();
    for pkg in pkgs {
        for dep in &pkg.internal_deps {
            edges.entry(dep.as_str()).or_default().push(&pkg.name);
        }
    }
    edges
}

/// Everything reachable from `start` along `edges` (includes `start`).
pub(crate) fn closure(start: &HashSet<String>, edges: &Edges<'_>) -> HashSet<String> {
    let mut seen = start.clone();
    let mut queue: Vec<String> = start.iter().cloned().collect();
    while let Some(name) = queue.pop() {
        for &next in edges.get(name.as_str()).into_iter().flatten() {
            if seen.insert(next.to_string()) {
                queue.push(next.to_string());
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn pkg(name: &str, deps: &[&str]) -> WorkspacePkg {
        WorkspacePkg {
            name: name.into(),
            dir: PathBuf::from(format!("/root/{name}")),
            scripts: vec![],
            internal_deps: deps.iter().map(|d| (*d).to_string()).collect(),
        }
    }

    /// core <- ui <- app ; docs standalone
    fn graph() -> Vec<WorkspacePkg> {
        vec![
            pkg("core", &[]),
            pkg("ui", &["core"]),
            pkg("app", &["ui"]),
            pkg("docs", &[]),
        ]
    }

    fn sorted(set: HashSet<String>) -> Vec<String> {
        let mut v: Vec<String> = set.into_iter().collect();
        v.sort();
        v
    }

    fn select_names(raw: &str) -> Vec<String> {
        sorted(select(&parse(raw).unwrap(), &graph(), Path::new("/root")).unwrap())
    }

    #[test]
    fn parses_the_grammar() {
        let name = |s: &str| Selector::Name(s.into());
        let changed = |s: &str| Selector::Changed(s.into());
        let cases = [
            ("ui", name("ui"), false, false),
            ("@acme/*", name("@acme/*"), false, false),
            ("[main]", changed("main"), false, false),
            ("...ui", name("ui"), true, false),
            ("ui...", name("ui"), false, true),
            ("...ui...", name("ui"), true, true),
            ("...[HEAD~1]", changed("HEAD~1"), true, false),
            ("[origin/main]...", changed("origin/main"), false, true),
        ];
        for (raw, selector, dependents, dependencies) in cases {
            assert_eq!(
                parse(raw).unwrap(),
                Filter {
                    selector,
                    dependents,
                    dependencies
                },
                "{raw}"
            );
        }
    }

    #[test]
    fn displays_round_trip() {
        for raw in ["ui", "...ui", "ui...", "...[main]...", "[HEAD~1]"] {
            assert_eq!(parse(raw).unwrap().to_string(), raw);
        }
    }

    #[test]
    fn rejects_empty_filters() {
        assert!(parse("").is_err());
        assert!(parse("...").is_err());
        assert!(parse("[]").is_err());
        assert!(parse("...[]").is_err());
    }

    #[test]
    fn expands_dependents_and_dependencies() {
        assert_eq!(select_names("ui"), ["ui"]);
        assert_eq!(select_names("...ui"), ["app", "ui"]);
        assert_eq!(select_names("ui..."), ["core", "ui"]);
        assert_eq!(select_names("...ui..."), ["app", "core", "ui"]);
        assert_eq!(select_names("...core"), ["app", "core", "ui"]);
        assert_eq!(select_names("*o*"), ["core", "docs"]);
        assert_eq!(select_names("nope"), Vec::<String>::new());
    }
}
