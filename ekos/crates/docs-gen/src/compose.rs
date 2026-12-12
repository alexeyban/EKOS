//! RFC 0292: compose the documentation of a data project into one tree.
//!
//! Pure: the generators' pages come in as text (the estate built in process, other generators read
//! from their staging directories by the CLI), and the composed tree comes out with the coverage
//! data. The composer
//!
//! 1. places every page by the profile ([`Profile::place`]) — a page no rule places, or that no
//!    artifact claims, goes to `architecture/other/` and is counted, never dropped;
//! 2. decides each artifact's state (generated, partial, manual, approved, not applicable,
//!    missing, not requested) from what was placed, the level and the sign-offs;
//! 3. rewrites every relative link to the page's new place (a link to a page this level does not
//!    render becomes plain text);
//! 4. adds the RFC 0292 front matter, builds the merged home and glossary, and the coverage page
//!    last.
//!
//! The output depends only on the input: a rerun on the same ledger is byte-identical
//! (`last_updated` is the ledger's commit time, never the wall clock).

use crate::profile::{Artifact, Level, Place, Priority, Profile};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One page (or asset) a generator produced, at the generator's own path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePage {
    pub generator: String,
    pub path: String,
    pub text: String,
}

/// A review subject's sign-off (RFC 0213). A subject with none is absent from the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignOff {
    Valid { by: String },
    Stale { reason: String },
}

pub struct ComposeInput<'a> {
    pub profile: &'a Profile,
    pub level: Level,
    pub pages: &'a [SourcePage],
    pub project: &'a str,
    /// The ledger's commit time, ISO 8601; `None` writes `unknown`.
    pub last_updated: Option<&'a str>,
    /// What identifies the ledger commit the pages were built from.
    pub ledger_commit: Option<&'a str>,
    /// The sources' revision (git head) at that commit.
    pub source_revision: Option<&'a str>,
    /// Artifact id or owner role → person (`[docs] owners`).
    pub owners: &'a BTreeMap<String, String>,
    /// Review subject → its sign-off.
    pub signoffs: &'a BTreeMap<String, SignOff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Approved,
    Generated,
    Partial,
    Manual,
    Missing,
    NotApplicable,
    NotRequested,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Approved => "approved",
            State::Generated => "generated",
            State::Partial => "partial",
            State::Manual => "manual",
            State::Missing => "missing",
            State::NotApplicable => "not applicable",
            State::NotRequested => "not requested",
        }
    }

    fn rendered(self) -> bool {
        matches!(
            self,
            State::Approved | State::Generated | State::Partial | State::Manual
        )
    }
}

/// One artifact on the coverage page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoverageRow {
    pub id: String,
    pub title: String,
    pub priority: Priority,
    pub owner: String,
    pub state: State,
    /// The page that holds it, when rendered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// What it still lacks, or why it is not there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub total: usize,
    pub approved: usize,
    pub generated: usize,
    pub partial: usize,
    pub manual: usize,
    pub missing: usize,
    pub not_applicable: usize,
    pub not_requested: usize,
}

impl Counts {
    fn add(&mut self, s: State) {
        self.total += 1;
        *match s {
            State::Approved => &mut self.approved,
            State::Generated => &mut self.generated,
            State::Partial => &mut self.partial,
            State::Manual => &mut self.manual,
            State::Missing => &mut self.missing,
            State::NotApplicable => &mut self.not_applicable,
            State::NotRequested => &mut self.not_requested,
        } += 1;
    }
}

/// The coverage data (RFC 0292 §5): the page renders it, the CLI records it as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub profile: String,
    pub level: String,
    pub headline: String,
    pub counts: BTreeMap<String, Counts>,
    pub artifacts: Vec<CoverageRow>,
    /// Pages no artifact claims, where they went (under `architecture/other/`).
    pub unclaimed: Vec<String>,
    /// Generator pages merged into a composer page: `generator:path → page`.
    pub merged: Vec<String>,
    /// Pages of artifacts this level does not render.
    pub not_rendered: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedPage {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composed {
    /// Sorted by path; Markdown pages and assets.
    pub pages: Vec<ComposedPage>,
    pub coverage: Coverage,
}

const OTHER: &str = "architecture/other";

fn is_page(path: &str) -> bool {
    path.ends_with(".md")
}

/// Split `---\n…\n---\n` front matter from the rest; lines without the fences.
fn split_front(text: &str) -> (Vec<&str>, &str) {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        return (rest[..end].lines().collect(), &rest[end + 5..]);
    }
    (Vec::new(), text)
}

/// A page's body without front matter and without its first `# ` heading.
fn body_of(text: &str) -> &str {
    let (_, rest) = split_front(text);
    let rest = rest.trim_start_matches('\n');
    match rest.strip_prefix("# ") {
        Some(r) => r
            .split_once('\n')
            .map_or("", |(_, b)| b.trim_start_matches('\n')),
        None => rest,
    }
}

fn front_title(text: &str) -> Option<String> {
    let (lines, _) = split_front(text);
    lines.iter().find_map(|l| {
        l.strip_prefix("title: ")
            .map(|v| v.trim().trim_matches('"').replace("\\\"", "\""))
    })
}

/// The `## heading` section of a body, without its heading line; up to the next `## `.
fn section<'a>(body: &'a str, heading: &str) -> Option<&'a str> {
    let marker = format!("## {heading}\n");
    let start = if body.starts_with(&marker) {
        0
    } else {
        body.find(&format!("\n{marker}"))? + 1
    };
    let after = &body[start + marker.len()..];
    let end = after.find("\n## ").map_or(after.len(), |i| i + 1);
    Some(after[..end].trim_matches('\n'))
}

fn yaml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// FNV-1a 64: a stable content hash with no dependency.
fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn manual(id: &str, default: &str) -> String {
    format!("<!-- ekos:manual id=\"{id}\" -->\n{default}\n<!-- /ekos:manual -->\n")
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = format!(
        "| {} |\n|{}\n",
        headers.join(" | "),
        "---|".repeat(headers.len())
    );
    for r in rows {
        out.push_str(&format!("| {} |\n", r.join(" | ")));
    }
    out
}

/// `../` per directory of `from`, then `to` — the estate's own link style.
fn rel(from: &str, to: &str) -> String {
    format!("{}{to}", "../".repeat(from.matches('/').count()))
}

/// `dir(base)` joined with a relative link target, normalised; `None` above the root.
fn resolve(base: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').collect();
    parts.pop();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Where each link target went: `(generator, original path)` → final path, or `None` when the
/// page is not rendered.
type Moves = BTreeMap<(String, String), Option<String>>;

/// Rewrite every relative Markdown link of a body written at `orig` by `generator` for its new
/// place `at`. A link to a page that is not rendered, or that its generator did not produce,
/// becomes its text; a link to anything else the composer does not know is left as written.
/// RFC 0298: `@<generator>/<path>` names another generator's page by its own path (the reader
/// layer links to the reference that way) and follows it like any other link.
fn rebase(body: &str, generator: &str, orig: &str, at: &str, moves: &Moves) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find("](") {
        let after = &rest[i + 2..];
        let Some(close) = after.find(')') else {
            break;
        };
        let target = &after[..close];
        let external = target.is_empty()
            || target.starts_with('#')
            || target.starts_with('/')
            || target.contains("://")
            || target.starts_with("mailto:")
            || target.contains(' ');
        let (path, frag) = target.split_once('#').map_or((target, ""), |(p, f)| (p, f));
        let other = path
            .strip_prefix('@')
            .and_then(|p| p.split_once('/'))
            .map(|(g, p)| (g.to_string(), p.to_string()));
        let moved = if let Some(key) = other {
            Some(moves.get(&key).unwrap_or(&None))
        } else if external {
            None
        } else {
            resolve(orig, path).and_then(|p| match moves.get(&(generator.to_string(), p.clone())) {
                Some(m) => Some(m),
                // A page its generator links to but did not produce (a skipped per-symbol page):
                // the text stays, the dead link goes.
                None if is_page(&p) => Some(&None),
                None => None,
            })
        };
        match moved {
            Some(Some(to)) => {
                out.push_str(&rest[..i + 2]);
                out.push_str(&rel(at, to));
                if !frag.is_empty() {
                    out.push('#');
                    out.push_str(frag);
                }
                out.push(')');
            }
            Some(None) => {
                // Not rendered at this level: keep the text, drop the link.
                let head = &rest[..i];
                match head.rfind('[') {
                    Some(open) => {
                        out.push_str(&head[..open]);
                        out.push_str(&head[open + 1..]);
                    }
                    None => out.push_str(head),
                }
            }
            None => out.push_str(&rest[..i + 2 + close + 1]),
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// One placed generator page.
struct Placed<'a> {
    src: &'a SourcePage,
    at: String,
    artifact: Option<&'a Artifact>,
}

struct Decided<'a> {
    artifact: &'a Artifact,
    state: State,
    page: Option<String>,
    missing: Option<String>,
}

fn owner(input: &ComposeInput<'_>, a: &Artifact) -> String {
    input
        .owners
        .get(&a.id)
        .or_else(|| input.owners.get(&a.owner_role))
        .cloned()
        .unwrap_or_else(|| a.owner_role.clone())
}

/// What the builders produced for one artifact, before the level is applied.
fn decide<'a>(
    a: &'a Artifact,
    placed: &[Placed<'a>],
    generators: &BTreeSet<&str>,
    merged: &BTreeMap<String, Vec<&SourcePage>>,
    signoffs: &BTreeMap<String, SignOff>,
) -> Decided<'a> {
    let d = |state, page: Option<String>, missing: Option<String>| Decided {
        artifact: a,
        state,
        page,
        missing,
    };
    if a.requires.iter().any(|g| !generators.contains(g.as_str())) {
        return d(
            State::NotApplicable,
            None,
            Some(format!("needs {}", a.requires.join(", "))),
        );
    }
    let own = placed
        .iter()
        .filter(|p| p.artifact.is_some_and(|x| x.id == a.id) && is_page(&p.at));
    let at_path = own.clone().any(|p| p.at == a.path);
    // The stand-in page of a pending artifact: the first `covers` pattern's shallowest page, an
    // `index.md` before its siblings.
    let first_cover = own
        .map(|p| {
            let cover = a
                .covers
                .iter()
                .position(|c| crate::profile::matches(c, &p.at))
                .unwrap_or(usize::MAX);
            let depth = p.at.matches('/').count();
            (cover, depth, !p.at.ends_with("/index.md"), p.at.clone())
        })
        .min()
        .map(|k| k.3);
    let f = &a.fill;
    let mut out = if let Some(g) = &f.generator {
        if !generators.contains(g.as_str()) {
            if f.fallback.is_some() {
                d(State::Manual, Some(a.path.clone()), None)
            } else if let Some(p) = first_cover.clone() {
                // Another generator wrote part of it (the source's review decisions under the ADRs).
                d(
                    State::Partial,
                    Some(p),
                    Some(format!("needs {g} for {}", a.path)),
                )
            } else {
                d(State::NotApplicable, None, Some(format!("needs {g}")))
            }
        } else if at_path {
            match &f.missing {
                Some(m) => d(State::Partial, Some(a.path.clone()), Some(m.clone())),
                None => d(State::Generated, Some(a.path.clone()), None),
            }
        } else if let Some(p) = first_cover.clone() {
            // An older generator (or one with less to say) wrote the detail but not the page:
            // the detail stays, standing in.
            d(
                State::Partial,
                Some(p),
                Some(format!("{g} wrote no {}", a.path)),
            )
        } else {
            d(
                State::Missing,
                None,
                Some(format!("nothing to show: {g} wrote no {}", a.path)),
            )
        }
    } else if let Some(r) = &f.pending {
        match first_cover {
            Some(p) => d(
                State::Partial,
                Some(p),
                Some(format!("the standard page ({r})")),
            ),
            None => d(State::Missing, None, Some(format!("not built yet ({r})"))),
        }
    } else if f.manual {
        d(State::Manual, Some(a.path.clone()), None)
    } else {
        // composer
        let name = f.composer.as_deref().unwrap_or_default();
        let has_input = match name {
            "home" | "coverage" => true,
            other => merged.contains_key(other),
        };
        if has_input {
            d(State::Generated, Some(a.path.clone()), None)
        } else {
            d(
                State::Missing,
                None,
                Some(format!("no generator produced a {name} page")),
            )
        }
    };
    if out.state == State::Generated
        && let Some(s) = a.review_subject.as_ref().and_then(|s| signoffs.get(s))
    {
        match s {
            SignOff::Valid { .. } => out.state = State::Approved,
            SignOff::Stale { reason } => {
                out.state = State::Partial;
                out.missing = Some(format!("sign-off stale: {reason}"));
            }
        }
    }
    out
}

/// Apply the level (RFC 0292 §6).
fn requested(level: Level, d: &Decided<'_>) -> bool {
    let p = d.artifact.priority;
    level.includes(p)
        || (level == Level::Auto
            && matches!(d.state, State::Generated | State::Partial | State::Approved))
}

fn front_matter(
    input: &ComposeInput<'_>,
    old: &[&str],
    title: &str,
    order: usize,
    d: &Decided<'_>,
    body: &str,
) -> String {
    const OURS: &[&str] = &[
        "doc_id:",
        "purpose:",
        "owner:",
        "status:",
        "version:",
        "last_updated:",
        "ledger_commit:",
        "source_revision:",
        "ekos_docs_profile:",
    ];
    let mut lines: Vec<String> = old
        .iter()
        .filter(|l| !OURS.iter().any(|k| l.starts_with(k)))
        .map(|l| (*l).to_string())
        .collect();
    if !lines.iter().any(|l| l.starts_with("title:")) {
        lines.insert(0, format!("title: {}", yaml_str(title)));
        lines.insert(1, format!("order: {order}"));
    }
    if !lines.iter().any(|l| l.starts_with("ekos_generated:")) {
        lines.push("ekos_generated: true".into());
    }
    let a = d.artifact;
    lines.push(format!("doc_id: {}", a.id));
    lines.push(format!("purpose: {}", yaml_str(&a.purpose)));
    lines.push(format!("owner: {}", yaml_str(&owner(input, a))));
    lines.push(format!("status: {}", d.state.as_str()));
    lines.push(format!(
        "version: {}.{:06x}",
        input.profile.version,
        fnv(body) & 0x00ff_ffff
    ));
    lines.push(format!(
        "last_updated: {}",
        input.last_updated.unwrap_or("unknown")
    ));
    lines.push(format!(
        "ledger_commit: {}",
        input.ledger_commit.unwrap_or("unknown")
    ));
    if let Some(r) = input.source_revision {
        lines.push(format!("source_revision: {r}"));
    }
    lines.push(format!("ekos_docs_profile: {}", input.profile.tag()));
    format!("---\n{}\n---\n", lines.join("\n"))
}

/// Every generator page placed and claimed; merged pages apart.
struct Layout<'a> {
    placed: Vec<Placed<'a>>,
    merged: BTreeMap<String, Vec<&'a SourcePage>>,
    unclaimed: Vec<String>,
}

/// Where one page goes and the artifact claiming it; an unclaimed page goes under `OTHER`.
fn place_one(profile: &Profile, at: String) -> (String, Option<&Artifact>, bool) {
    if !is_page(&at) {
        return (at, None, false);
    }
    let artifact = profile
        .claim(&at)
        .filter(|a| a.fill.composer.is_none() || a.path != at);
    match artifact {
        Some(a) => (at, Some(a), false),
        None if at.starts_with(&format!("{OTHER}/")) => (at, None, true),
        None => (format!("{OTHER}/{at}"), None, true),
    }
}

/// 1. Placement and claims; two pages on one path, or a page on a composer's path, are refused.
fn place_all<'a>(profile: &'a Profile, pages: &'a [SourcePage]) -> Result<Layout<'a>, String> {
    let mut l = Layout {
        placed: Vec::new(),
        merged: BTreeMap::new(),
        unclaimed: Vec::new(),
    };
    for src in pages {
        let at = match profile.place(&src.generator, &src.path) {
            Some(Place::Merge(m)) => {
                l.merged.entry(m).or_default().push(src);
                continue;
            }
            Some(Place::Path(p)) => p,
            None => format!("{OTHER}/{}/{}", src.generator, src.path),
        };
        let (at, artifact, unclaimed) = place_one(profile, at);
        if unclaimed {
            l.unclaimed.push(at.clone());
        }
        l.placed.push(Placed { src, at, artifact });
    }
    l.unclaimed.sort();
    let mut seen = BTreeSet::new();
    if let Some(p) = l.placed.iter().find(|p| !seen.insert(p.at.as_str())) {
        return Err(format!("two pages are placed at {}", p.at));
    }
    if let Some(a) = profile
        .artifacts
        .iter()
        .find(|a| (a.fill.composer.is_some() || a.fill.manual) && seen.contains(a.path.as_str()))
    {
        return Err(format!(
            "a generator page is placed at {}, the composer's",
            a.path
        ));
    }
    Ok(l)
}

/// RFC 0298 R4: one subject, one page. A generator's per-table source page
/// (`source/tables/<schema>.<table>.md`) for a table the estate's data model also has a page for
/// is superseded: links to it go to the estate's page, and it stays one release as a stub
/// pointing there. Matched by table name; a name two pages of either side share is left alone.
fn superseded(l: &Layout<'_>) -> BTreeMap<String, String> {
    let key = |title: &str| {
        title
            .rsplit('.')
            .next()
            .unwrap_or(title)
            .trim_matches(['"', '`'])
            .to_ascii_uppercase()
    };
    let table_page =
        |at: &str, dir: &str| at.starts_with(dir) && is_page(at) && !at.ends_with("/index.md");
    let mut estate: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut other: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for p in &l.placed {
        let Some(title) = front_title(&p.src.text) else {
            continue;
        };
        if p.src.generator == "estate" && table_page(&p.at, "source/data-model/") {
            estate.entry(key(&title)).or_default().push(&p.at);
        } else if p.src.generator != "estate" && table_page(&p.at, "source/tables/") {
            other.entry(key(&title)).or_default().push(&p.at);
        }
    }
    other
        .into_iter()
        .filter_map(
            |(k, pages)| match (pages.as_slice(), estate.get(&k).map(Vec::as_slice)) {
                ([old], Some([new])) => Some(((*old).to_string(), (*new).to_string())),
                _ => None,
            },
        )
        .collect()
}

/// The stub a superseded page leaves for one release.
fn redirect_body(title: &str, at: &str, to: &str) -> String {
    format!(
        "\n# {title}\n\nThis table is documented on one page now: [{title}]({}) in the source data model holds its columns, keys, code values and lineage. This page stays for one release so that old links still lead there.\n",
        rel(at, to)
    )
}

/// 2. Every artifact's state, then the level.
fn decide_all<'a>(input: &ComposeInput<'a>, l: &Layout<'a>) -> Vec<Decided<'a>> {
    let generators: BTreeSet<&str> = input.pages.iter().map(|p| p.generator.as_str()).collect();
    let mut decided: Vec<Decided<'a>> = input
        .profile
        .artifacts
        .iter()
        .filter(|a| !a.frame)
        .map(|a| decide(a, &l.placed, &generators, &l.merged, input.signoffs))
        .collect();
    for d in &mut decided {
        if d.state == State::NotApplicable || requested(input.level, d) {
            continue;
        }
        // Keep the reason it has (not built yet, nothing produced); a purely manual one is offered.
        let p = d.artifact.priority.as_str();
        if d.missing.is_none() || d.state == State::Partial {
            d.missing = Some(format!("available with --profile {p}"));
        }
        d.state = State::NotRequested;
        d.page = None;
    }
    decided
}

/// Whether a page claimed by `a` (or by none) is rendered.
fn renders(by_id: &BTreeMap<&str, &Decided<'_>>, a: Option<&Artifact>) -> bool {
    a.is_none_or(|a| by_id.get(a.id.as_str()).is_none_or(|d| d.state.rendered()))
}

/// 3. Where every original page went, and the merged pages as listed on the coverage page.
fn moves_of(
    profile: &Profile,
    l: &Layout<'_>,
    by_id: &BTreeMap<&str, &Decided<'_>>,
) -> (Moves, Vec<String>) {
    let mut moves: Moves = BTreeMap::new();
    let gone = superseded(l);
    for p in &l.placed {
        let to = match gone.get(&p.at) {
            Some(estate) => Some(estate.clone()),
            None => renders(by_id, p.artifact).then(|| p.at.clone()),
        };
        moves.insert((p.src.generator.clone(), p.src.path.clone()), to);
    }
    let mut merged_list = Vec::new();
    for (name, srcs) in &l.merged {
        let to = profile.composer_path(name).map(str::to_string);
        for s in srcs {
            moves.insert((s.generator.clone(), s.path.clone()), to.clone());
            merged_list.push(format!(
                "{}:{} → {}",
                s.generator,
                s.path,
                to.as_deref().unwrap_or("?")
            ));
        }
    }
    merged_list.sort();
    (moves, merged_list)
}

/// 4. The placed generator pages, rebased and with front matter; how many were not rendered.
fn render_placed(
    input: &ComposeInput<'_>,
    l: &Layout<'_>,
    by_id: &BTreeMap<&str, &Decided<'_>>,
    moves: &Moves,
) -> (Vec<ComposedPage>, usize) {
    let other = Artifact {
        id: "OTHER".into(),
        title: "Other".into(),
        priority: Priority::Should,
        owner_role: "Data Architect".into(),
        path: format!("{OTHER}/index.md"),
        purpose: "A generator page no artifact of the profile claims.".into(),
        fill: Default::default(),
        covers: vec![],
        requires: vec![],
        review_subject: None,
        frame: true,
    };
    let other_d = Decided {
        artifact: &other,
        state: State::Generated,
        page: None,
        missing: None,
    };
    let mut out = Vec::new();
    let mut not_rendered = 0;
    let gone = superseded(l);
    for p in &l.placed {
        if let Some(to) = gone.get(&p.at)
            && renders(by_id, p.artifact)
        {
            let d = p.artifact.map_or(&other_d, |a| by_id[a.id.as_str()]);
            let (old, _) = split_front(&p.src.text);
            let title = front_title(&p.src.text).unwrap_or_default();
            let rest = redirect_body(&title, &p.at, to);
            let fm = front_matter(input, &old, &p.at, 50, d, &rest);
            out.push(ComposedPage {
                path: p.at.clone(),
                text: format!("{fm}{rest}"),
            });
        } else if !is_page(&p.at) {
            out.push(ComposedPage {
                path: p.at.clone(),
                text: p.src.text.clone(),
            });
        } else if !renders(by_id, p.artifact) {
            not_rendered += 1;
        } else {
            let d = p.artifact.map_or(&other_d, |a| by_id[a.id.as_str()]);
            let (old, rest) = split_front(&p.src.text);
            let rest = rebase(rest, &p.src.generator, &p.src.path, &p.at, moves);
            let fm = front_matter(input, &old, &p.at, 50, d, &rest);
            out.push(ComposedPage {
                path: p.at.clone(),
                text: format!("{fm}{rest}"),
            });
        }
    }
    (out, not_rendered)
}

/// A page for each requested manual artifact, for a person to write.
fn stub_pages(input: &ComposeInput<'_>, decided: &[Decided<'_>]) -> Vec<ComposedPage> {
    decided
        .iter()
        .filter(|d| d.state == State::Manual)
        .map(|d| {
            let a = d.artifact;
            let body = format!(
                "{}\n\n{}",
                a.purpose,
                manual(
                    &format!("{}.body", a.id.to_ascii_lowercase()),
                    &format!("_To be written by the {}._", owner(input, a))
                )
            );
            composer_page(input, &a.path, &a.title, d, &body)
        })
        .collect()
}

/// (artifact, merge name, (generator, section heading) in order).
type Merged = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// The pages merged into one composer page (the glossary, the risk and technical-debt
/// registers): one section per generator, the data product's first.
const MERGED: &[Merged] = &[
    (
        "BUS-GLOSS",
        "glossary",
        &[
            ("lakehouse-docs", "Terms of the data product"),
            ("estate", "Terms of the source application"),
        ],
    ),
    (
        "RISK",
        "risks",
        &[
            ("lakehouse-docs", "Data product"),
            ("estate", "Source application"),
        ],
    ),
    (
        "DEBT",
        "tech-debt",
        &[
            ("lakehouse-docs", "Data product"),
            ("estate", "Source application"),
        ],
    ),
];

fn merged_page(
    input: &ComposeInput<'_>,
    l: &Layout<'_>,
    by_id: &BTreeMap<&str, &Decided<'_>>,
    moves: &Moves,
    (id, name, sections): Merged,
) -> Option<ComposedPage> {
    let d = by_id.get(id).filter(|d| d.state.rendered())?;
    let path = &d.artifact.path;
    let srcs = l.merged.get(name).cloned().unwrap_or_default();
    let mut body = String::new();
    for (generator, heading) in sections {
        for s in srcs.iter().filter(|s| s.generator == *generator) {
            let b = rebase(body_of(&s.text), &s.generator, &s.path, path, moves);
            body.push_str(&format!("## {heading}\n\n{}\n\n", demote(b.trim_end())));
        }
    }
    Some(composer_page(
        input,
        path,
        &d.artifact.title,
        d,
        body.trim_end(),
    ))
}

/// A merged page's own headings go one level down, under its generator's section.
fn demote(body: &str) -> String {
    let mut fence = false;
    body.lines()
        .map(|line| {
            if line.trim_start().starts_with("```") {
                fence = !fence;
            }
            if !fence && line.starts_with("##") {
                format!("#{line}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 5. The coverage data.
fn coverage_of(
    input: &ComposeInput<'_>,
    decided: &[Decided<'_>],
    unclaimed: Vec<String>,
    merged: Vec<String>,
    not_rendered: usize,
) -> Coverage {
    let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
    let mut rows = Vec::new();
    for d in decided {
        counts
            .entry(d.artifact.priority.as_str().to_string())
            .or_default()
            .add(d.state);
        rows.push(CoverageRow {
            id: d.artifact.id.clone(),
            title: d.artifact.title.clone(),
            priority: d.artifact.priority,
            owner: owner(input, d.artifact),
            state: d.state,
            page: d.page.clone(),
            missing: d.missing.clone(),
        });
    }
    Coverage {
        profile: input.profile.tag(),
        level: input.level.as_str().to_string(),
        headline: headline(counts.get("must")),
        counts,
        artifacts: rows,
        unclaimed,
        merged,
        not_rendered,
    }
}

/// A frame artifact (home, coverage) as generated.
fn frame<'a>(profile: &'a Profile, id: &str) -> Result<Decided<'a>, String> {
    let artifact = profile
        .artifact(id)
        .ok_or_else(|| format!("the profile has no {id} artifact"))?;
    Ok(Decided {
        artifact,
        state: State::Generated,
        page: None,
        missing: None,
    })
}

/// Compose the tree.
pub fn compose(input: &ComposeInput<'_>) -> Result<Composed, String> {
    let profile = input.profile;
    let layout = place_all(profile, input.pages)?;
    let decided = decide_all(input, &layout);
    let by_id: BTreeMap<&str, &Decided<'_>> = decided
        .iter()
        .map(|d| (d.artifact.id.as_str(), d))
        .collect();
    let (moves, merged_list) = moves_of(profile, &layout, &by_id);

    let (mut out, not_rendered) = render_placed(input, &layout, &by_id, &moves);
    out.extend(stub_pages(input, &decided));
    out.extend(
        MERGED
            .iter()
            .filter_map(|m| merged_page(input, &layout, &by_id, &moves, *m)),
    );

    let coverage = coverage_of(
        input,
        &decided,
        layout.unclaimed.clone(),
        merged_list,
        not_rendered,
    );
    let cov = frame(profile, "COVERAGE")?;
    let cov_path = cov.artifact.path.as_str();
    out.push(composer_page(
        input,
        cov_path,
        &cov.artifact.title,
        &cov,
        &coverage_body(&coverage, cov_path),
    ));
    let home = frame(profile, "HOME")?;
    let body = home_body(
        input,
        &coverage,
        &decided,
        &layout.merged,
        &moves,
        &home.artifact.path,
        cov_path,
    );
    out.push(composer_page(
        input,
        &home.artifact.path,
        &format!("{} — data documentation", input.project),
        &home,
        &body,
    ));

    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Composed {
        pages: out,
        coverage,
    })
}

fn composer_page(
    input: &ComposeInput<'_>,
    path: &str,
    title: &str,
    d: &Decided<'_>,
    body: &str,
) -> ComposedPage {
    let rest = format!("\n# {title}\n\n{}\n", body.trim_end());
    let fm = front_matter(input, &[], title, 0, d, &rest);
    ComposedPage {
        path: path.to_string(),
        text: format!("{fm}{rest}"),
    }
}

fn headline(must: Option<&Counts>) -> String {
    let Some(c) = must else {
        return "Must: none in this profile".into();
    };
    let applicable = c.total - c.not_applicable;
    let mut s = format!(
        "Must: {} of {applicable} generated",
        c.generated + c.approved
    );
    for (n, word) in [
        (c.approved, "approved"),
        (c.partial, "partial"),
        (c.manual, "manual"),
        (c.missing, "missing"),
        (c.not_applicable, "not applicable"),
    ] {
        if n > 0 {
            s.push_str(&format!(", {n} {word}"));
        }
    }
    s
}

fn coverage_body(c: &Coverage, here: &str) -> String {
    let mut b = format!(
        "**{}.**\n\nEvery artifact of the `{}` profile at level `{}`: whether EKOS generated it from evidence, whether a person has to write it, and what is still missing.\n",
        c.headline, c.profile, c.level
    );
    for (p, title) in [
        (Priority::Must, "Must"),
        (Priority::Should, "Should"),
        (Priority::Enterprise, "Enterprise"),
    ] {
        let rows: Vec<Vec<String>> = c
            .artifacts
            .iter()
            .filter(|r| r.priority == p)
            .map(|r| {
                vec![
                    format!("`{}`", r.id),
                    cell(&r.title),
                    cell(&r.owner),
                    r.state.as_str().to_string(),
                    r.page
                        .as_deref()
                        .map(|pg| format!("[{}]({})", cell(pg), rel(here, pg)))
                        .unwrap_or_default(),
                    cell(r.missing.as_deref().unwrap_or("")),
                ]
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        b.push_str(&format!("\n## {title}\n\n"));
        b.push_str(&table(
            &["id", "artifact", "owner", "state", "page", "missing"],
            &rows,
        ));
    }
    b.push_str("\n## Pages outside the standard\n\n");
    if c.unclaimed.is_empty() {
        b.push_str("Every generated page belongs to an artifact.\n");
    } else {
        b.push_str(&format!(
            "{} generated page(s) belong to no artifact of the profile and are kept under `{OTHER}/`:\n\n",
            c.unclaimed.len()
        ));
        for u in &c.unclaimed {
            b.push_str(&format!("- [{}]({})\n", cell(u), rel(here, u)));
        }
    }
    if !c.merged.is_empty() {
        b.push_str("\n## Merged pages\n\n");
        for m in &c.merged {
            b.push_str(&format!("- `{m}`\n"));
        }
    }
    if c.not_rendered > 0 {
        b.push_str(&format!(
            "\n{} generated page(s) belong to artifacts this level does not request; `--profile enterprise` renders them.\n",
            c.not_rendered
        ));
    }
    b
}

fn home_body(
    input: &ComposeInput<'_>,
    coverage: &Coverage,
    decided: &[Decided<'_>],
    merged: &BTreeMap<String, Vec<&SourcePage>>,
    moves: &Moves,
    here: &str,
    coverage_path: &str,
) -> String {
    let guide = decided
        .iter()
        .find(|d| d.artifact.path == GUIDE && d.state.rendered())
        .and_then(|d| d.page.clone());
    let mut b = format!(
        "Documentation of **{}**, composed by EKOS from its knowledge ledger and the pipeline's own output: {}the reference sections below hold every table, column and rule.\n\n",
        input.project,
        if guide.is_some() {
            "start with the guide for what you came to do; "
        } else {
            ""
        }
    );
    b.push_str(&manual(
        "home.purpose",
        "_What this data product is for, in a sentence or two._",
    ));
    // RFC 0298 R15: start from the reader and the task.
    if let Some(g) = &guide {
        let link = |text: &str, path: &str| format!("[{text}]({})", rel(here, path));
        b.push_str("\n## Start here\n\n");
        b.push_str(&format!(
            "- **You analyse the data:** {}, then the core entities in {}.\n",
            link("the questions the marts answer", "guide/questions.md"),
            link("the guide", g)
        ));
        b.push_str(&format!(
            "- **You join the engineering team:** {} — data flow, the standard silver pattern, runbooks.\n",
            link("the guide's engineering section", &format!("{g}#if-you-join-the-engineering-team"))
        ));
        b.push_str(&format!(
            "- **You look after the data:** {}.\n",
            link("what needs attention", "guide/attention.md")
        ));
        b.push_str(&format!(
            "- **You review the architecture:** {} and the appendix below.\n",
            link(
                "the guide's architecture section",
                &format!("{g}#if-you-review-the-architecture")
            )
        ));
    }
    b.push_str("\n## Contents\n");
    for s in &input.profile.sections {
        let prefix = format!("{}/", s.dir);
        let items: Vec<String> = decided
            .iter()
            .filter(|d| d.artifact.path.starts_with(&prefix) && d.state.rendered())
            .filter_map(|d| {
                let page = d.page.as_deref()?;
                Some(format!(
                    "- [{}]({})",
                    cell(&d.artifact.title),
                    rel(here, page)
                ))
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        b.push_str(&format!("\n### {}\n\n{}\n", s.title, items.join("\n")));
    }
    let homes: &[&SourcePage] = merged.get("home").map_or(&[], Vec::as_slice);
    let estate_home = input
        .pages
        .iter()
        .find(|p| p.generator == "estate" && p.path == "index.md");
    let labelled: Vec<(&str, &SourcePage)> = estate_home
        .map(|p| ("Source estate", p))
        .into_iter()
        .chain(homes.iter().map(|p| ("Data product", *p)))
        .collect();
    b.push_str("\n## At a glance\n");
    for (label, p) in &labelled {
        let body = body_of(&p.text);
        if let Some(sec) = section(body, "At a glance") {
            let t = front_title(&p.text).unwrap_or_else(|| p.generator.clone());
            b.push_str(&format!(
                "\n### {label} ({})\n\n{}\n",
                cell(&t),
                rebase(sec, &p.generator, &p.path, here, moves)
            ));
        }
    }
    // RFC 0298 R15: the checklist is an appendix.
    b.push_str(&format!(
        "\n## Appendix: documentation coverage\n\n**{}** — the standard deliverables, which exist and which need a person: [Documentation coverage]({}).\n",
        coverage.headline,
        rel(here, coverage_path)
    ));
    // RFC 0298 R14: provenance in a collapsed footer.
    b.push_str(&format!(
        "\n<details><summary>Provenance</summary>\n\n- ledger committed: {}\n- ledger commit: {}\n- profile: `{}`, level `{}`\n",
        input.last_updated.unwrap_or("unknown"),
        input.ledger_commit.unwrap_or("unknown"),
        input.profile.tag(),
        input.level.as_str()
    ));
    for (label, p) in &labelled {
        let body = body_of(&p.text);
        if let Some(sec) = section(body, "Provenance") {
            let t = front_title(&p.text).unwrap_or_else(|| p.generator.clone());
            b.push_str(&format!(
                "\n**{label} ({})**\n\n{}\n",
                cell(&t),
                rebase(sec, &p.generator, &p.path, here, moves)
            ));
        }
    }
    b.push_str("\n</details>\n");
    b
}

/// RFC 0298: the reader layer's start page.
pub const GUIDE: &str = "guide/index.md";

#[cfg(test)]
mod tests {
    use super::*;

    fn page(generator: &str, path: &str, title: &str, body: &str) -> SourcePage {
        SourcePage {
            generator: generator.into(),
            path: path.into(),
            text: format!(
                "---\ntitle: \"{title}\"\norder: 1\nekos_generated: true\n---\n\n# {title}\n\n{body}\n"
            ),
        }
    }

    /// RFC 0293: the estate's model and dictionary pages.
    const MODEL_PAGES: &str = "conceptual-model.md logical-model.md logical-model/c.md \
        physical-model.md data-dictionary.md data-dictionary/c.md";

    fn estate() -> Vec<SourcePage> {
        vec![
            page(
                "estate",
                "index.md",
                "shop",
                "Intro.\n\n## At a glance\n\n| | count |\n|---|---|\n| tables | 2 |\n\n## Contents\n\n- [Data model](data-model/index.md)\n\n## Provenance\n\n- ledger committed: x\n",
            ),
            page(
                "estate",
                "data-model/index.md",
                "Data model",
                "See [orders](c/c_order.md).",
            ),
            page(
                "estate",
                "data-model/c/c_order.md",
                "C_ORDER",
                "Area [c](../../data-model/c/index.md). Logic [doc](../../logic/x.md). Web [w](https://x.org/a.md).",
            ),
            page("estate", "data-model/c/index.md", "c", "tables"),
            page("estate", "logic/index.md", "Logic", "routines"),
            page("estate", "logic/x.md", "x", "body"),
            page(
                "estate",
                "glossary/index.md",
                "Glossary",
                "1 term.\n\n[B](b.md) (1)",
            ),
            page("estate", "glossary/b.md", "Glossary B", "term"),
            page(
                "estate",
                "findings/index.md",
                "Findings",
                "none. Gone: [old](../gone.md)",
            ),
        ]
        .into_iter()
        .chain(
            MODEL_PAGES
                .split_whitespace()
                .map(|p| page("estate", p, p, "model")),
        )
        .collect()
    }

    fn lakehouse() -> Vec<SourcePage> {
        vec![
            page(
                "lakehouse-docs",
                "index.md",
                "shop — data documentation",
                "## At a glance\n\n| | Value |\n|---|---|\n| Silver models | 3 |\n\n## Provenance\n\n| | |\n|---|---|\n| Pipeline commit | `abc` |\n",
            ),
            page(
                "lakehouse-docs",
                "business/index.md",
                "Business",
                "Purpose. [Glossary](glossary.md)",
            ),
            page(
                "lakehouse-docs",
                "business/glossary.md",
                "Glossary",
                "| term | mart |\n|---|---|\n| Customer | dim |",
            ),
            page(
                "lakehouse-docs",
                "lineage/index.md",
                "Lineage",
                "[columns](column-lineage.md)",
            ),
            page(
                "lakehouse-docs",
                "lineage/column-lineage.md",
                "Column lineage",
                "rows",
            ),
            page(
                "lakehouse-docs",
                "target/index.md",
                "Target",
                "[home](../index.md)",
            ),
            page(
                "lakehouse-docs",
                "governance/data-dictionary.md",
                "Dictionary",
                "cols",
            ),
            page("lakehouse-docs", "extra/odd.md", "Odd", "x"),
        ]
    }

    fn run(pages: &[SourcePage], level: Level) -> Composed {
        let profile = Profile::data_project();
        let owners = BTreeMap::from([("Data Steward".to_string(), "Ana".to_string())]);
        let signoffs = BTreeMap::from([("scope".to_string(), SignOff::Valid { by: "bo".into() })]);
        compose(&ComposeInput {
            profile: &profile,
            level,
            pages,
            project: "shop",
            last_updated: Some("2026-12-08T09:00:00Z"),
            ledger_commit: Some("0123456789ab"),
            source_revision: None,
            owners: &owners,
            signoffs: &signoffs,
        })
        .unwrap()
    }

    fn get<'a>(c: &'a Composed, path: &str) -> &'a str {
        &c.pages
            .iter()
            .find(|p| p.path == path)
            .unwrap_or_else(|| {
                panic!(
                    "no {path} in {:?}",
                    c.pages.iter().map(|p| &p.path).collect::<Vec<_>>()
                )
            })
            .text
    }

    fn state(c: &Composed, id: &str) -> State {
        c.coverage
            .artifacts
            .iter()
            .find(|r| r.id == id)
            .unwrap()
            .state
    }

    #[test]
    fn the_estate_alone_goes_under_source_with_target_slots_not_applicable() {
        let c = run(&estate(), Level::Auto);
        let paths: Vec<&str> = c.pages.iter().map(|p| p.path.as_str()).collect();
        for p in [
            "index.md",
            "coverage.md",
            "business/glossary.md",
            "business/index.md",
            "source/overview.md",
            "source/data-model/c/c_order.md",
            "source/logic/index.md",
            "source/glossary/b.md",
        ] {
            assert!(paths.contains(&p), "{p} missing from {paths:?}");
        }
        assert!(!paths.contains(&"source/glossary/index.md"), "merged");
        assert_eq!(state(&c, "DM-TGT-PHY"), State::NotApplicable);
        assert_eq!(state(&c, "PR-STM"), State::NotApplicable);
        // No lakehouse business page: the overview is a stub for a person.
        assert_eq!(state(&c, "BUS-OVW"), State::Manual);
        assert!(get(&c, "business/index.md").contains("<!-- ekos:manual id=\"bus-ovw.body\" -->"));
        // A signed-off subject approves; a covered page makes a pending artifact partial.
        assert_eq!(state(&c, "DM-SRC-PHY"), State::Approved);
        let src = c
            .coverage
            .artifacts
            .iter()
            .find(|r| r.id == "DA-SRC")
            .unwrap();
        assert_eq!(src.state, State::Partial);
        assert_eq!(
            src.page.as_deref(),
            Some("source/overview.md"),
            "the stand-in is the first cover's page"
        );
        assert_eq!(state(&c, "SRC-LOGIC"), State::Generated);
        assert_eq!(state(&c, "DM-SRC-LOG"), State::Generated);
        assert_eq!(state(&c, "DM-SRC-DICT"), State::Generated);
        assert_eq!(state(&c, "DM-SRC-CON"), State::Generated);
        assert!(c.coverage.unclaimed.is_empty());
        assert!(
            get(&c, "source/findings/index.md").contains("Gone: old\n"),
            "a link to a page nobody produced becomes text"
        );
    }

    /// RFC 0298 R4: a generator's source table page for a table the estate documents becomes a
    /// stub pointing at the estate's page, and every link to it goes there directly.
    #[test]
    fn a_source_table_page_the_estate_also_writes_becomes_a_stub() {
        let mut pages = estate();
        pages.extend(lakehouse());
        pages.push(page(
            "lakehouse-docs",
            "source/tables/adempiere.c_order.md",
            "ADEMPIERE.C_ORDER",
            "| # | Column | Type |\n|---|---|---|\n| 1 | `C_ORDER_ID` | `bigint` |\n",
        ));
        pages.push(page(
            "lakehouse-docs",
            "target/transformations/TR-001.md",
            "TR-001",
            "From [ADEMPIERE.C_ORDER](../../source/tables/adempiere.c_order.md#columns).",
        ));
        let c = run(&pages, Level::Auto);
        let stub = get(&c, "source/tables/adempiere.c_order.md");
        assert!(!stub.contains("| Column |"), "{stub}");
        assert!(
            stub.contains("[ADEMPIERE.C_ORDER](../../source/data-model/c/c_order.md)"),
            "{stub}"
        );
        let tr = get(&c, "target/transformations/TR-001.md");
        assert!(
            tr.contains("(../../source/data-model/c/c_order.md#columns)"),
            "links skip the stub: {tr}"
        );
    }

    /// RFC 0298: `@<generator>/<path>` reaches another generator's page; one it did not produce
    /// becomes text.
    #[test]
    fn a_link_may_name_another_generators_page() {
        let mut pages = estate();
        pages.extend(lakehouse());
        pages.push(page(
            "estate",
            "findings/index.md",
            "Findings",
            "See [the dictionary](@lakehouse-docs/governance/data-dictionary.md#c) and [gone](@lakehouse-docs/none.md).",
        ));
        pages.retain(|p| {
            !(p.generator == "estate"
                && p.path == "findings/index.md"
                && !p.text.contains("@lakehouse"))
        });
        let c = run(&pages, Level::Auto);
        let f = get(&c, "source/findings/index.md");
        assert!(
            f.contains("[the dictionary](../../governance/data-dictionary.md#c)"),
            "{f}"
        );
        assert!(f.contains("and gone."), "{f}");
    }

    #[test]
    fn links_follow_their_pages_and_the_front_matter_is_added() {
        let c = run(&estate(), Level::Auto);
        let order = get(&c, "source/data-model/c/c_order.md");
        assert!(
            order.contains("[c](../../../source/data-model/c/index.md)"),
            "{order}"
        );
        assert!(
            order.contains("[doc](../../../source/logic/x.md)"),
            "{order}"
        );
        assert!(
            order.contains("[w](https://x.org/a.md)"),
            "external links stay"
        );
        assert!(order.contains("doc_id: DM-SRC-PHY\n"));
        assert!(order.contains("status: approved\n"));
        assert!(order.contains("last_updated: 2026-12-08T09:00:00Z\n"));
        assert!(order.contains("ledger_commit: 0123456789ab\n"));
        assert!(order.contains("ekos_docs_profile: data-project@2\n"));
        assert!(
            order.contains("title: \"C_ORDER\"\n"),
            "the generator's title is kept"
        );
        let gloss = get(&c, "business/glossary.md");
        assert!(
            gloss.contains("owner: \"Ana\""),
            "owner from [docs] owners by role"
        );
        assert!(gloss.contains("## Terms of the source application"));
        assert!(gloss.contains("[B](../source/glossary/b.md)"), "{gloss}");
        let home = get(&c, "index.md");
        assert!(
            home.contains("### Source estate (shop)\n\n| | count |"),
            "{home}"
        );
        assert!(home.contains("[Documentation coverage](coverage.md)"));
    }

    #[test]
    fn with_the_lakehouse_one_tree_holds_both_and_odd_pages_are_counted() {
        let mut pages = estate();
        pages.extend(lakehouse());
        let c = run(&pages, Level::Auto);
        assert_eq!(state(&c, "BUS-OVW"), State::Generated);
        assert_eq!(state(&c, "PR-LIN"), State::Generated);
        assert_eq!(
            state(&c, "PR-STM"),
            State::Partial,
            "an older lakehouse-docs' column lineage stands in for the mapping"
        );
        assert_eq!(state(&c, "PR-TR"), State::Missing, "no specification page");
        assert_eq!(state(&c, "DM-TGT-DICT"), State::Generated);
        let phy = c
            .coverage
            .artifacts
            .iter()
            .find(|r| r.id == "DM-TGT-PHY")
            .unwrap();
        assert_eq!(
            phy.state,
            State::Partial,
            "detail without its page stays, standing in"
        );
        assert_eq!(phy.page.as_deref(), Some("target/index.md"));
        assert_eq!(state(&c, "DM-TGT-LOG"), State::Missing);
        assert_eq!(
            c.coverage.unclaimed,
            vec!["architecture/other/extra/odd.md".to_string()]
        );
        let target = get(&c, "target/index.md");
        assert!(
            target.contains("[home](../index.md)"),
            "a link to a merged home goes to the composed one"
        );
        let gloss = get(&c, "business/glossary.md");
        let product = gloss.find("## Terms of the data product").unwrap();
        let source = gloss.find("## Terms of the source application").unwrap();
        assert!(product < source);
        let home = get(&c, "index.md");
        assert!(home.contains("### Data product (shop — data documentation)"));
        assert!(home.contains("Pipeline commit"));
        assert!(
            c.coverage
                .merged
                .contains(&"lakehouse-docs:index.md → index.md".to_string())
        );
    }

    #[test]
    fn levels_decide_what_is_rendered() {
        let c = run(&estate(), Level::Must);
        assert_eq!(state(&c, "SRC-LOGIC"), State::NotRequested);
        assert!(!c.pages.iter().any(|p| p.path.starts_with("source/logic/")));
        let order = get(&c, "source/data-model/c/c_order.md");
        assert!(
            order.contains("Logic doc."),
            "a link to a page not rendered is its text: {order}"
        );
        assert!(c.coverage.not_rendered >= 2);
        // Auto: a purely manual artifact above Must is offered, not rendered.
        let c = run(&estate(), Level::Auto);
        let roadmap = c
            .coverage
            .artifacts
            .iter()
            .find(|r| r.id == "ROADMAP")
            .unwrap();
        assert_eq!(roadmap.state, State::NotRequested);
        assert_eq!(
            roadmap.missing.as_deref(),
            Some("available with --profile enterprise")
        );
        let talend = c
            .coverage
            .artifacts
            .iter()
            .find(|r| r.id == "SRC-TALEND")
            .unwrap();
        assert_eq!(talend.state, State::NotRequested);
        assert_eq!(
            talend.missing.as_deref(),
            Some("nothing to show: estate wrote no source/talend/index.md"),
            "an artifact with nothing to document says so, not that a level would add it"
        );
        let c = run(&estate(), Level::Enterprise);
        assert_eq!(state(&c, "ROADMAP"), State::Manual);
        assert!(get(&c, "architecture/decisions/roadmap.md").contains("ekos:manual"));
    }

    #[test]
    fn the_headline_counts_must_artifacts() {
        let c = run(&estate(), Level::Auto);
        assert!(
            c.coverage.headline.starts_with("Must: "),
            "{}",
            c.coverage.headline
        );
        assert!(c.coverage.headline.contains("not applicable"));
        assert!(get(&c, "coverage.md").contains(&c.coverage.headline));
    }

    #[test]
    fn a_rerun_is_byte_identical_and_input_order_does_not_matter() {
        let mut pages = estate();
        pages.extend(lakehouse());
        let a = run(&pages, Level::Auto);
        pages.reverse();
        let b = run(&pages, Level::Auto);
        assert_eq!(a, b);
    }

    #[test]
    fn a_stale_sign_off_makes_an_approved_artifact_partial() {
        let profile = Profile::data_project();
        let pages = estate();
        let signoffs = BTreeMap::from([(
            "conflicts".to_string(),
            SignOff::Stale {
                reason: "2 items changed".into(),
            },
        )]);
        let c = compose(&ComposeInput {
            profile: &profile,
            level: Level::Auto,
            pages: &pages,
            project: "shop",
            last_updated: None,
            ledger_commit: None,
            source_revision: None,
            owners: &BTreeMap::new(),
            signoffs: &signoffs,
        })
        .unwrap();
        let f = c
            .coverage
            .artifacts
            .iter()
            .find(|r| r.id == "SRC-FIND")
            .unwrap();
        assert_eq!(f.state, State::Partial);
        assert_eq!(
            f.missing.as_deref(),
            Some("sign-off stale: 2 items changed")
        );
        assert!(get(&c, "source/findings/index.md").contains("last_updated: unknown\n"));
    }

    #[test]
    fn the_registers_merge_both_sides_and_decisions_are_records() {
        let mut pages = estate();
        pages.extend(lakehouse());
        for (g, path, body) in [
            (
                "estate",
                "findings/risks.md",
                "Risks.\n\n| severity | risk |\n|---|---|\n| Medium | `ReferenceCycle` a → b |\n\n## Mitigations\n\nx",
            ),
            (
                "estate",
                "findings/tech-debt.md",
                "Debt. [Findings](index.md)",
            ),
            ("estate", "review-decisions/index.md", "[scope](scope.md)"),
            (
                "estate",
                "review-decisions/scope.md",
                "- **Status:** Accepted",
            ),
            (
                "lakehouse-docs",
                "architecture/decisions/risks.md",
                "| High | Rule DQ-012 fails | [DQ-012](../../quality/data-quality-rules.md) |",
            ),
            (
                "lakehouse-docs",
                "architecture/decisions/tech-debt.md",
                "| doc coverage | 4/8 |",
            ),
            (
                "lakehouse-docs",
                "architecture/decisions/index.md",
                "[ADR-001](ADR-001-x.md) [risks](risks.md)",
            ),
            (
                "lakehouse-docs",
                "architecture/decisions/ADR-001-x.md",
                "- **Status:** Accepted",
            ),
            (
                "lakehouse-docs",
                "quality/data-quality-rules.md",
                "| DQ-012 |",
            ),
        ] {
            pages.push(page(g, path, path, body));
        }
        let c = run(&pages, Level::Auto);
        for id in ["RISK", "DEBT", "ADR", "DQ-RULES"] {
            assert_eq!(state(&c, id), State::Generated, "{id}");
        }
        let risks = get(&c, "architecture/decisions/risks.md");
        let (product, source) = risks.split_once("## Source application").unwrap();
        assert!(
            product.contains("## Data product") && product.contains("Rule DQ-012 fails"),
            "{risks}"
        );
        assert!(
            product.contains("](../../quality/data-quality-rules.md)"),
            "{risks}"
        );
        assert!(source.contains("`ReferenceCycle` a → b"), "{risks}");
        assert!(
            source.contains("### Mitigations"),
            "a merged page's headings go one level down: {risks}"
        );
        // The estate's link to its findings page follows that page under source/.
        assert!(
            get(&c, "architecture/decisions/tech-debt.md")
                .contains("](../../source/findings/index.md)")
        );
        // The lakehouse index's link to the merged register goes to the composed page.
        let index = get(&c, "architecture/decisions/index.md");
        assert!(
            index.contains("[risks](../../architecture/decisions/risks.md)"),
            "{index}"
        );
        assert!(get(&c, "architecture/decisions/review-decisions/scope.md").contains("Accepted"));
        assert!(
            !c.pages.iter().any(|p| p.path == "source/findings/risks.md"),
            "merged, not placed"
        );
        // Without lakehouse-docs, the source's review decisions alone make the ADRs partial.
        let mut alone = estate();
        alone.push(page(
            "estate",
            "review-decisions/index.md",
            "Review decisions",
            "x",
        ));
        alone.push(page("estate", "findings/risks.md", "Risk register", "x"));
        let c = run(&alone, Level::Auto);
        assert_eq!(state(&c, "ADR"), State::Partial);
        assert_eq!(state(&c, "RISK"), State::Generated);
        assert_eq!(state(&c, "DQ-RULES"), State::NotApplicable);
    }

    /// RFC 0295: the solution-architecture and operations artifacts come from lakehouse-docs;
    /// without it, a page another generator wrote under their `covers` keeps them partial.
    const SOLUTION: [&str; 17] = [
        "DA-SRC", "DA-FLOW", "DA-INT", "DA-LIFE", "DA-CONS", "SA-C4-1", "SA-C4-2", "SA-C4-3",
        "SA-DEPL", "SA-SEC", "SA-STACK", "SA-NFR", "SA-CAP", "OPS-MON", "OPS-RB", "OPS-BR",
        "OPS-CICD",
    ];

    #[test]
    fn solution_artifacts_come_from_lakehouse_docs() {
        let pages: Vec<SourcePage> = LAKEHOUSE_PAGES
            .split_whitespace()
            .map(|p| page("lakehouse-docs", p, p, "x"))
            .chain(estate())
            .collect();
        let c = run(&pages, Level::Enterprise);
        for id in SOLUTION {
            assert_eq!(state(&c, id), State::Generated, "{id}");
        }
        let mut alone = estate();
        alone.push(page("curated", "Architecture.md", "Architecture", "x"));
        let c = run(&alone, Level::Enterprise);
        assert_eq!(
            state(&c, "DA-SRC"),
            State::Partial,
            "the estate's source overview"
        );
        assert_eq!(
            state(&c, "SA-C4-3"),
            State::Partial,
            "the curated decomposition"
        );
        assert!(c.pages.iter().any(|p| p.path == "source/overview.md"));
        assert!(
            c.pages
                .iter()
                .any(|p| p.path == "architecture/application/Architecture.md")
        );
        assert_eq!(state(&c, "SA-C4-2"), State::NotApplicable);
        assert_eq!(state(&c, "OPS-RB"), State::NotApplicable);
    }

    /// Every page lakehouse-docs writes for its Pagila fixture (`tools/lakehouse-docs/tests/fixtures`
    /// in ekos-lakehouse, 2026-12-10), plus the conditional `target/other-models.md`.
    const LAKEHOUSE_PAGES: &str = "architecture/decisions.md architecture/index.md business/glossary.md \
        business/index.md governance/data-dictionary.md governance/index.md \
        governance/pii-and-security.md index.md lineage/column-lineage.md lineage/index.md \
        operations/changelog.md operations/index.md operations/runbook.md \
        operations/schema-changes.md operations/sla.md quality/code-quality.md quality/data-tests.md \
        quality/health.md quality/index.md quality/reconciliation.md source/er-diagram.md \
        source/index.md source/tables/public.address.md target/bronze.md target/gold/index.md \
        target/gold/marts/rentals_by_customer_month.md target/index.md target/silver/er-diagram.md \
        target/silver/index.md target/silver/tables/public__address.md target/other-models.md \
        target/conceptual-model.md target/logical-model.md target/physical-model.md \
        target/gold/dimensional-model.md target/history-strategy.md \
        architecture/naming-conventions.md lineage/source-to-target-mapping.md \
        lineage/stm/source-to-bronze.md lineage/stm/gold-to-source.md \
        target/transformations/index.md target/transformations/TR-001-gold__x.md \
        business/business-rules.md business/requirements.md operations/pipeline-catalog.md \
        operations/error-handling.md quality/data-quality-rules.md governance/data-classification.md \
        governance/data-ownership.md governance/metadata.md architecture/decisions/index.md \
        architecture/decisions/ADR-001-load-engine.md architecture/decisions/risks.md \
        architecture/decisions/tech-debt.md source/systems.md architecture/data-flow.md \
        architecture/integration-patterns.md architecture/data-lifecycle.md architecture/consumers.md \
        architecture/system-context.md architecture/containers.md architecture/components.md \
        architecture/deployment.md architecture/security.md architecture/technology-stack.md \
        architecture/nfr.md architecture/capacity.md operations/monitoring.md \
        operations/runbooks/index.md operations/runbooks/bronze.md operations/backup-recovery.md \
        operations/ci-cd.md";

    /// Every kind of page the estate (RFC 0214/0254/0265) and the curated summary write.
    const ESTATE_PAGES: &str = "index.md data-model/index.md data-model/c/index.md \
        data-model/c/c_order.md glossary/index.md glossary/b.md glossary/other.md \
        lifecycles/index.md logic/index.md logic/documentno.md history/index.md history/x.md \
        findings/index.md talend/index.md talend/p/index.md talend/p/jobs/ja.md \
        talend/p/assessment.md conceptual-model.md logical-model.md logical-model/c.md \
        physical-model.md data-dictionary.md data-dictionary/c.md findings/risks.md \
        findings/tech-debt.md review-decisions/index.md review-decisions/scope.md";
    const CURATED_PAGES: &str = "README.md Architecture.md API.md SequenceDiagrams.md";

    #[test]
    fn every_page_the_generators_write_is_claimed_by_the_profile() {
        let mut pages = Vec::new();
        for (generator, list) in [
            ("lakehouse-docs", LAKEHOUSE_PAGES),
            ("estate", ESTATE_PAGES),
            ("curated", CURATED_PAGES),
        ] {
            for path in list.split_whitespace() {
                pages.push(page(generator, path, path, "x"));
            }
        }
        let c = run(&pages, Level::Enterprise);
        assert!(
            c.coverage.unclaimed.is_empty(),
            "pages no artifact claims: {:?}",
            c.coverage.unclaimed
        );
        assert_eq!(c.coverage.not_rendered, 0);
        let written = c.pages.len();
        let merged = c.coverage.merged.len();
        let composer_pages = 5; // home, glossary, coverage, risks, tech-debt
        let stubs = c
            .coverage
            .artifacts
            .iter()
            .filter(|r| r.state == State::Manual)
            .count();
        assert_eq!(
            written,
            pages.len() - merged + composer_pages + stubs,
            "nothing is dropped: every input page is written or merged"
        );
    }

    #[test]
    fn two_pages_on_one_path_are_refused() {
        let mut pages = estate();
        pages.push(page("lakehouse-docs", "source/overview.md", "x", "y"));
        let profile = Profile::data_project();
        let e = compose(&ComposeInput {
            profile: &profile,
            level: Level::Auto,
            pages: &pages,
            project: "shop",
            last_updated: None,
            ledger_commit: None,
            source_revision: None,
            owners: &BTreeMap::new(),
            signoffs: &BTreeMap::new(),
        })
        .unwrap_err();
        assert!(e.contains("source/overview.md"), "{e}");
    }
}
