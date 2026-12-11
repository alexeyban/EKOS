//! RFC 0292: a documentation profile — the standard deliverables of a data project, mapped onto
//! one documentation tree.
//!
//! The profile is data (`profiles/<name>.yaml`, compiled in). It says where each generator's pages
//! go ([`Profile::place`]), which standard artifact claims a placed page ([`Profile::claim`]), and
//! what each artifact is: priority, owner role, purpose, how it is filled. The composer
//! ([`crate::compose`]) does the rest.

use glob::{MatchOptions, Pattern};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The built-in data-project profile.
pub const DATA_PROJECT: &str = include_str!("../profiles/data-project.yaml");

/// The generators the composer knows. A profile may name only these.
pub const GENERATORS: &[&str] = &["estate", "curated", "lakehouse-docs"];

/// Pages the composer itself builds.
pub const COMPOSERS: &[&str] = &["home", "glossary", "coverage", "risks", "tech-debt"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Must,
    Should,
    Enterprise,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Must => "must",
            Priority::Should => "should",
            Priority::Enterprise => "enterprise",
        }
    }
}

/// Which artifacts are rendered and counted (RFC 0292 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Must,
    Should,
    Enterprise,
    /// Every Must artifact, plus every higher one the builders fill at least partly.
    Auto,
}

impl Level {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "must" => Ok(Level::Must),
            "should" => Ok(Level::Should),
            "enterprise" => Ok(Level::Enterprise),
            "auto" => Ok(Level::Auto),
            other => Err(format!(
                "unknown --profile level '{other}': expected auto, must, should or enterprise"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Must => "must",
            Level::Should => "should",
            Level::Enterprise => "enterprise",
            Level::Auto => "auto",
        }
    }

    /// Whether a fixed level includes `p`; `Auto` includes only Must here (the rest is decided by
    /// what the builders filled).
    pub fn includes(self, p: Priority) -> bool {
        match self {
            Level::Must | Level::Auto => p == Priority::Must,
            Level::Should => p <= Priority::Should,
            Level::Enterprise => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub version: u32,
    pub placement: Vec<Placement>,
    pub sections: Vec<Section>,
    pub artifacts: Vec<Artifact>,
}

/// One placement rule: pages of `generator` whose path matches `from` go to `to` (`{path}` is the
/// page's own path), or are merged into a composer page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub generator: String,
    pub from: String,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub merge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub dir: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub title: String,
    pub priority: Priority,
    pub owner_role: String,
    pub path: String,
    pub purpose: String,
    pub fill: Fill,
    /// Further placed pages this artifact claims (detail pages, or an interim page while its own
    /// builder is pending).
    #[serde(default)]
    pub covers: Vec<String>,
    /// Generators that must be present, else the artifact is not applicable.
    #[serde(default)]
    pub requires: Vec<String>,
    /// The RFC 0213 review subject whose valid sign-off makes the artifact `approved`.
    #[serde(default)]
    pub review_subject: Option<String>,
    /// A page of the tree itself, not a standard artifact: never counted.
    #[serde(default)]
    pub frame: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    #[serde(default)]
    pub generator: Option<String>,
    /// The generated page still lacks this.
    #[serde(default)]
    pub missing: Option<String>,
    /// No builder yet: the RFC that adds it.
    #[serde(default)]
    pub pending: Option<String>,
    #[serde(default)]
    pub manual: bool,
    #[serde(default)]
    pub composer: Option<String>,
    /// `manual`: render a stub when the generator is absent.
    #[serde(default)]
    pub fallback: Option<String>,
}

/// Where a generator's page goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Path(String),
    /// Merged into the composer page of that name.
    Merge(String),
}

const OPTS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// `**` alone matches every path; `dir/**` every path below `dir`; anything else is a glob.
pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    if pattern == "**" {
        return true;
    }
    if let Some(dir) = pattern.strip_suffix("/**")
        && !dir.contains(['*', '?', '['])
    {
        return path.starts_with(dir) && path[dir.len()..].starts_with('/');
    }
    Pattern::new(pattern).is_ok_and(|p| p.matches_with(path, OPTS))
}

impl Profile {
    /// Parse and check a profile.
    pub fn parse(text: &str) -> Result<Self, String> {
        let p: Profile = serde_yaml::from_str(text).map_err(|e| format!("profile: {e}"))?;
        p.check()?;
        Ok(p)
    }

    /// The built-in data-project profile.
    pub fn data_project() -> Self {
        Self::parse(DATA_PROJECT).expect("the built-in profile is checked by its tests")
    }

    /// `name@version`, the value of the composer's deletion marker.
    pub fn tag(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    fn check(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for a in &self.artifacts {
            if !ids.insert(a.id.as_str()) {
                return Err(format!("profile: artifact id {} twice", a.id));
            }
            if !paths.insert(a.path.as_str()) {
                return Err(format!("profile: path {} claimed by two artifacts", a.path));
            }
            if !self
                .sections
                .iter()
                .any(|s| a.path.starts_with(&format!("{}/", s.dir)))
                && !a.frame
            {
                return Err(format!("profile: {} is outside every section", a.path));
            }
            let f = &a.fill;
            let kinds = usize::from(f.generator.is_some())
                + usize::from(f.pending.is_some())
                + usize::from(f.manual)
                + usize::from(f.composer.is_some());
            if kinds != 1 {
                return Err(format!(
                    "profile: {} must be filled one way (generator, pending, manual or composer)",
                    a.id
                ));
            }
            for g in f.generator.iter().chain(&a.requires) {
                if !GENERATORS.contains(&g.as_str()) {
                    return Err(format!("profile: {} names unknown generator {g}", a.id));
                }
            }
            if let Some(c) = &f.composer
                && !COMPOSERS.contains(&c.as_str())
            {
                return Err(format!("profile: {} names unknown composer {c}", a.id));
            }
            if f.fallback.as_deref().is_some_and(|x| x != "manual") {
                return Err(format!("profile: {} fallback must be manual", a.id));
            }
            for c in &a.covers {
                Pattern::new(c).map_err(|e| format!("profile: {} covers {c}: {e}", a.id))?;
            }
        }
        for r in &self.placement {
            if !GENERATORS.contains(&r.generator.as_str()) {
                return Err(format!(
                    "profile: placement names unknown generator {}",
                    r.generator
                ));
            }
            match (&r.to, &r.merge) {
                (Some(_), None) => {}
                (None, Some(m)) if COMPOSERS.contains(&m.as_str()) => {}
                _ => {
                    return Err(format!(
                        "profile: placement {} {} needs one of to or merge (home, glossary, risks, tech-debt)",
                        r.generator, r.from
                    ));
                }
            }
        }
        Ok(())
    }

    /// Where a generator's page goes; `None` when no rule places it.
    pub fn place(&self, generator: &str, path: &str) -> Option<Place> {
        let r = self
            .placement
            .iter()
            .find(|r| r.generator == generator && matches(&r.from, path))?;
        Some(match (&r.to, &r.merge) {
            (Some(to), _) => Place::Path(to.replace("{path}", path)),
            (None, Some(m)) => Place::Merge(m.clone()),
            (None, None) => unreachable!("checked"),
        })
    }

    /// The artifact a placed page belongs to: the first whose path is the page, else the first
    /// whose `covers` matches it.
    pub fn claim(&self, path: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.path == path).or_else(|| {
            self.artifacts
                .iter()
                .find(|a| a.covers.iter().any(|c| matches(c, path)))
        })
    }

    pub fn artifact(&self, id: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.id == id)
    }

    /// The composer page of a name (`home`, `glossary`, `coverage`).
    pub fn composer_path(&self, name: &str) -> Option<&str> {
        self.artifacts
            .iter()
            .find(|a| a.fill.composer.as_deref() == Some(name))
            .map(|a| a.path.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_profile_parses_and_is_consistent() {
        let p = Profile::data_project();
        assert_eq!(p.tag(), "data-project@1");
        for c in COMPOSERS {
            assert!(p.composer_path(c).is_some(), "no artifact for composer {c}");
        }
        let must = p
            .artifacts
            .iter()
            .filter(|a| !a.frame && a.priority == Priority::Must)
            .count();
        assert!((17..=21).contains(&must), "{must} Must artifacts");
        // Every pending artifact names the child RFC that fills it.
        for a in &p.artifacts {
            if let Some(r) = &a.fill.pending {
                assert!(
                    ["RFC 0293", "RFC 0294", "RFC 0295", "RFC 0296", "RFC 0297"]
                        .contains(&r.as_str()),
                    "{}: {r}",
                    a.id
                );
            }
        }
    }

    #[test]
    fn placement_moves_the_estate_under_source_and_merges_homes_and_glossaries() {
        let p = Profile::data_project();
        let path = |g: &str, x: &str| p.place(g, x);
        assert_eq!(
            path("estate", "index.md"),
            Some(Place::Path("source/overview.md".into()))
        );
        assert_eq!(
            path("estate", "data-model/c/c_order.md"),
            Some(Place::Path("source/data-model/c/c_order.md".into()))
        );
        assert_eq!(
            path("estate", "glossary/index.md"),
            Some(Place::Merge("glossary".into()))
        );
        assert_eq!(
            path("estate", "glossary/b.md"),
            Some(Place::Path("source/glossary/b.md".into()))
        );
        assert_eq!(
            path("lakehouse-docs", "index.md"),
            Some(Place::Merge("home".into()))
        );
        assert_eq!(
            path("lakehouse-docs", "target/bronze.md"),
            Some(Place::Path("target/bronze.md".into()))
        );
        assert_eq!(
            path("curated", "README.md"),
            Some(Place::Path("architecture/application/README.md".into()))
        );
        assert_eq!(path("unknown", "x.md"), None);
    }

    #[test]
    fn claims_take_the_exact_path_first_then_the_first_matching_cover() {
        let p = Profile::data_project();
        let id = |x: &str| p.claim(x).map(|a| a.id.as_str());
        assert_eq!(id("source/data-model/c/c_order.md"), Some("DM-SRC-PHY"));
        assert_eq!(id("source/glossary/b.md"), Some("BUS-GLOSS"));
        assert_eq!(id("target/transformations/TR-001-x.md"), Some("PR-TR"));
        assert_eq!(id("target/silver/tables/a.md"), Some("DM-TGT-PHY"));
        assert_eq!(id("lineage/column-lineage.md"), Some("PR-STM"));
        assert_eq!(id("lineage/index.md"), Some("PR-LIN"));
        assert_eq!(id("governance/data-dictionary.md"), Some("DM-TGT-DICT"));
        assert_eq!(id("governance/index.md"), Some("GOV-META"));
        assert_eq!(id("operations/sla.md"), Some("SA-NFR"));
        assert_eq!(id("operations/runbook.md"), Some("OPS-RB"));
        assert_eq!(id("architecture/application/API.md"), Some("SA-C4-3"));
        assert_eq!(id("nowhere.md"), None);
    }

    #[test]
    fn a_bad_profile_is_refused_with_its_reason() {
        let base =
            "name: x\nversion: 1\nplacement: []\nsections: [{dir: a, title: A}]\nartifacts:\n";
        let art = |extra: &str| {
            format!(
                "{base}  - {{id: A, title: A, priority: must, owner_role: r, path: a/x.md, purpose: p, {extra}}}\n"
            )
        };
        assert!(Profile::parse(&art("fill: {manual: true}")).is_ok());
        let e = Profile::parse(&art("fill: {manual: true, pending: RFC 1}")).unwrap_err();
        assert!(e.contains("one way"), "{e}");
        let e = Profile::parse(&art("fill: {generator: nope}")).unwrap_err();
        assert!(e.contains("unknown generator"), "{e}");
        let twice = format!(
            "{}  - {{id: A, title: B, priority: must, owner_role: r, path: a/y.md, purpose: p, fill: {{manual: true}}}}\n",
            art("fill: {manual: true}")
        );
        assert!(Profile::parse(&twice).unwrap_err().contains("twice"));
        let e = Profile::parse(&art("fill: {manual: true}, colour: red")).unwrap_err();
        assert!(e.contains("colour"), "{e}");
    }

    #[test]
    fn levels() {
        assert!(Level::Auto.includes(Priority::Must));
        assert!(!Level::Auto.includes(Priority::Should));
        assert!(Level::Should.includes(Priority::Should));
        assert!(!Level::Should.includes(Priority::Enterprise));
        assert!(Level::Enterprise.includes(Priority::Enterprise));
        assert!(Level::parse("most").is_err());
    }
}
