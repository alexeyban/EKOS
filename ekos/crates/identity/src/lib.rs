//! Identity Resolution — merges synonymous `KirObject`s across sources.
//!
//! See RFC 0007 for the algorithm design.
//!
//! # Usage
//!
//! ```rust,ignore
//! use ekos_identity::{DefaultResolver, IdentityResolver};
//! let result = DefaultResolver::new().resolve(&kir_graph);
//! for proposal in &result.proposals {
//!     println!("merge {:?} → '{}'", proposal.source_ids, proposal.canonical_name);
//! }
//! ```

pub mod cross_system;
pub mod similarity;
pub mod treasury;

use std::collections::HashMap;

use ekos_kir::{KirGraph, KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};

// ── Public types ──────────────────────────────────────────────────────────────

/// Name + structural similarity between two candidates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarityScore {
    pub name: f32,
    pub structural: f32,
    pub combined: f32,
}

/// Bump when `DefaultResolver`'s scoring changes what it proposes. `ekos compile`'s semantic pass
/// runs the resolver and caches its output by input only, so its version string carries this
/// number (a test there checks it): otherwise a scoring change is served from the cache.
/// `2` = RFC 0224 (word-level candidates); `3` = equal columns no longer outweigh the words;
/// `4` = dbt models and sources are never candidates (RFC 0325).
pub const SCORING_VERSION: u32 = 4;

/// A proposed merge of two or more `KirObject`s into one canonical identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeProposal {
    /// ID of the canonical (authoritative) object — the Union-Find root.
    pub canonical_id: KirId,
    /// Chosen canonical name (taken from the Union-Find root object).
    pub canonical_name: String,
    /// Kind shared by all merged objects.
    pub canonical_kind: ObjectKind,
    /// IDs of all objects in this merge group (includes the canonical).
    pub source_ids: Vec<KirId>,
    /// Highest pairwise similarity score within this group.
    pub confidence: f32,
    /// `true` only if every member of this group shares the exact same
    /// `name_for_similarity` after normalization (RFC 0063).
    ///
    /// RFC 0060 found that no single confidence threshold on the current scoring formula
    /// separates every real known-good merge from every real known-wrong one — they interleave
    /// (e.g. two distinct real pipelines, `Build Private Images GHCR`/`Build Public Images GHCR`,
    /// score 0.9277, higher than the known-correct `Adam Rutkowski`/`Adam` merge at 0.9000).
    /// Every one of RFC 0060's residual known-wrong pairs is a *fuzzy* name match, but so is
    /// every one of its known-*correct* merges — fuzzy matching itself is the judgment call, not
    /// a threshold band. Exact-vs-fuzzy is the dividing line that is actually safe to automate on:
    /// two objects with the literal same normalized name carry none of that ambiguity. A group is
    /// "exact" only if **every** member matches the canonical exactly — a group that rode in on
    /// one exact and one fuzzy pairwise link (via Union-Find transitivity) is conservatively
    /// treated as fuzzy, since transitivity can chain a safe pair to an unsafe one.
    pub exact_name_match: bool,
}

/// Type of identity conflict.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Two objects share the same normalised name but have different `ObjectKind`s.
    SameNameDifferentKind,
}

/// An identity conflict that blocks automatic merging.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictReport {
    pub kind: ConflictKind,
    pub ids: Vec<KirId>,
    pub description: String,
}

/// Aggregated counters from one resolution run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResolutionStats {
    pub candidates_evaluated: usize,
    pub pairs_compared: usize,
    pub merges_proposed: usize,
    pub conflicts_detected: usize,
}

/// The full output of one identity resolution pass.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ResolutionResult {
    pub proposals: Vec<MergeProposal>,
    pub conflicts: Vec<ConflictReport>,
    pub stats: ResolutionStats,
}

// ── Trait ─────────────────────────────────────────────────────────────────────

pub trait IdentityResolver: Send + Sync {
    fn resolve(&self, graph: &KirGraph) -> ResolutionResult;
}

// ── DefaultResolver ──────────────────────────────────────────────────────────

/// Stricter merge threshold applied to `Custom("Concept")` objects (RFC 0026).
///
/// Concepts are LLM-extracted from free prose, so they are the highest-cardinality
/// and most name-collision-prone kind this compiler produces: two documents can
/// name unrelated things almost identically. Unlike `Custom("Section")` they must
/// stay mergeable — cross-document concept linking is the whole point of RFC 0026 —
/// so instead of excluding them from resolution they get a higher bar to clear.
pub const CONCEPT_MERGE_THRESHOLD: f32 = 0.95;

/// Default merge threshold (RFC 0060). Was 0.85 through RFC 0007; raised here after real,
/// unedited `analytics/` (Plausible Analytics) data showed 0.85 auto-merges genuinely distinct
/// real objects across every kind that reaches `structural_score`'s "no comparable data" fallback
/// (`Table`, `Person`, `Document`, `Pipeline` alike — see `structural_score`'s doc comment) — not
/// a kind-specific defect, a property of the 0.85 operating point itself. Verified against 16 real
/// pairs read directly from `analytics/`'s git history and compiled schema (8 `Person` merge
/// proposals — 3 genuinely the same contributor under different git author names/usernames, 5
/// genuinely different real people; 5 `Table` proposals sharing a common base-schema "spine"; 2
/// `Document` proposals; 2 `Pipeline` proposals): at 0.85, 16 of 17 known-wrong real merges pass
/// (only the one with the lowest structural overlap, `shield_rules_country`/`shield_rules_ip`,
/// happens to already fail); raising to 0.90 keeps all 3 known-correct merges intact while
/// rejecting 14 of the 17 known-wrong ones. **Not a complete fix** — 3 of the 17 (pairs whose
/// names alone score higher than some of the correct merges' names, e.g. `Build Private Images
/// GHCR`/`Build Public Images GHCR`) still incorrectly clear even 0.90, and no single threshold on
/// this two-term formula separates every real case tested (the known-correct and known-wrong
/// combined scores genuinely interleave above 0.90) — documented honestly in RFC 0060 rather than
/// tuned further on a 17-example sample. The residual cases are exactly the class of judgment call
/// RFC 0029's cross-system `unconfirmed`-until-reviewed flow already exists for; extending that
/// review step to same-source merges too is future work, not done here.
pub const DEFAULT_MERGE_THRESHOLD: f32 = 0.90;

/// A `Custom("Concept")` whose normalised name has fewer words than this is
/// never a blocking candidate — see `MIN_CONCEPT_NAME_CHARS`.
const MIN_CONCEPT_NAME_WORDS: usize = 2;

/// A `Custom("Concept")` whose normalised name is shorter than this is never a
/// blocking candidate. Generic short phrases ("data", "the API", "system") name
/// different things in every document that uses them, so they would collapse into
/// one canonical object on name similarity alone — the devlog_27 failure shape.
const MIN_CONCEPT_NAME_CHARS: usize = 8;

#[derive(Debug, Clone)]
pub struct ResolverConfig {
    /// Minimum combined similarity score to propose a merge. Default: `DEFAULT_MERGE_THRESHOLD`.
    pub merge_threshold: f32,
    /// Per-`ObjectKind` overrides of `merge_threshold`, keyed on the kind's
    /// `Display` form. The lookup itself is kind-agnostic; only the defaults
    /// seeded below know about specific kinds.
    pub kind_thresholds: HashMap<String, f32>,
}

impl Default for ResolverConfig {
    fn default() -> Self {
        Self {
            merge_threshold: DEFAULT_MERGE_THRESHOLD,
            kind_thresholds: HashMap::from([("Concept".to_string(), CONCEPT_MERGE_THRESHOLD)]),
        }
    }
}

/// Name-similarity resolver using Jaro-Winkler + blocking (RFC 0007).
pub struct DefaultResolver {
    config: ResolverConfig,
}

impl Default for DefaultResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultResolver {
    pub fn new() -> Self {
        Self {
            config: ResolverConfig::default(),
        }
    }

    pub fn with_threshold(mut self, threshold: f32) -> Self {
        self.config.merge_threshold = threshold;
        self
    }

    /// Override the merge threshold for one `ObjectKind`, named by its `Display`
    /// form (e.g. `"Table"`, `"Concept"`).
    pub fn with_kind_threshold(mut self, kind: impl Into<String>, threshold: f32) -> Self {
        self.config.kind_thresholds.insert(kind.into(), threshold);
        self
    }

    /// Threshold that applies to a given object — its kind's override if one is
    /// configured, otherwise the global `merge_threshold`.
    fn threshold_for(&self, obj: &KirObject) -> f32 {
        self.config
            .kind_thresholds
            .get(&format!("{}", obj.kind))
            .copied()
            .unwrap_or(self.config.merge_threshold)
    }

    fn score(&self, a: &KirObject, b: &KirObject) -> SimilarityScore {
        let (ra, rb) = (name_for_similarity(a), name_for_similarity(b));
        let na = similarity::normalize(ra);
        let nb = similarity::normalize(rb);
        // RFC 0224: names that differ by a whole word are a parent and its child or two siblings,
        // not two spellings of one thing — except people, whose short and full names do match
        // (`Robert` / `RobertJoonas`, RFC 0060).
        // Identical table rows (one PDF table extracted twice) still outweigh the words. Identical
        // columns do not: tables of one application share their audit columns (iDempiere's
        // `AD_Client_ID`, `Created`, … — and a migration script may state only those), so equal
        // column sets are common between tables that are not the same.
        let structural = structural_score(a, b);
        let same_content = structural >= 0.99 && has_rows(a) && has_rows(b);
        let words_differ = a.kind != ObjectKind::Person
            && b.kind != ObjectKind::Person
            && !same_content
            && !similarity::token_compatible(ra, rb);
        let name = if words_differ {
            0.0
        } else {
            similarity::jaro_winkler(&na, &nb)
        };
        let combined = 0.7 * name + 0.3 * structural;
        SimilarityScore {
            name,
            structural,
            combined,
        }
    }
}

/// RFC 0093: a same-name-different-kind group is an expected, non-conflicting co-existence —
/// not a genuine ambiguity worth flagging — when it consists of **exactly** a `Custom("Technology")`
/// (a declared `package.json` dependency, `package_json_analyzer.rs`) and one or more
/// `Custom("JsModule")` objects that all look like a real bare package specifier (not starting
/// with `.`, `..`, or `/` — the same syntactic rule Node's own module resolution uses to tell
/// "resolve from `node_modules`" apart from "resolve relative to this file"). A `JsModule` is
/// created for *every* real `import` specifier equally (`javascript_analyzer.rs`'s
/// `handle_import`), including local/relative ones with no `Technology` counterpart at all — the
/// bare-specifier check keeps this exclusion from also silently hiding a real (if rare) collision
/// between an unrelated `Technology` and a same-named local file import. A third kind mixed into
/// the group still conflicts as before — this only ever narrows the specific, well-understood
/// two-kind pair, never widens to "any name match involving a Technology or JsModule."
fn is_expected_technology_jsmodule_pair<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    let technology = ObjectKind::Custom("Technology".to_string());
    let js_module = ObjectKind::Custom("JsModule".to_string());
    let mut saw_technology = false;
    for obj in group {
        if obj.kind == technology {
            saw_technology = true;
        } else if obj.kind == js_module {
            if obj.name.starts_with('.') || obj.name.starts_with('/') {
                return false;
            }
        } else {
            return false;
        }
    }
    saw_technology
}

/// RFC 0147: a same-name-different-kind group of **exactly** `Custom("PerlPackage")` and
/// `Custom("PerlSymbol")` objects is an expected, non-conflicting co-existence, for the same
/// reason [`is_expected_technology_jsmodule_pair`] narrows its own pair — and this one is
/// mechanically guaranteed rather than merely likely.
///
/// A Perl package is a namespace; a Perl sub is a function inside one. They are categorically
/// different entities, so a name match between them is never evidence that they are the same
/// thing, and a reviewer has nothing to decide. What makes it *common* is that
/// `similarity::normalize` lowercases: real Perl routinely names a method after the module it
/// works with, so `use Template;` (Template Toolkit — one of the most widely used CPAN modules
/// there is) and `sub template` differ only in case. Found live on LedgerSMB, where that exact
/// pair was the single conflict in a 272-package run and would have failed `ekos resolve` by
/// default on most real Perl codebases — training users to reach for `--force`, which is the one
/// outcome that would make the detector worthless.
///
/// A third kind mixed into the group still conflicts as before: this only ever narrows the
/// specific two-kind pair, never widens to "any name match involving a Perl object."
fn is_expected_perl_package_symbol_pair<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    let package = ObjectKind::Custom("PerlPackage".to_string());
    let symbol = ObjectKind::Custom("PerlSymbol".to_string());
    let mut saw_package = false;
    let mut saw_symbol = false;
    for obj in group {
        if obj.kind == package {
            saw_package = true;
        } else if obj.kind == symbol {
            saw_symbol = true;
        } else {
            return false;
        }
    }
    saw_package && saw_symbol
}

/// RFC 0324: a group of **only** `Custom("PhpClass")` and `Custom("PhpSymbol")` objects, for the
/// reason [`is_expected_perl_package_symbol_pair`] gives its pair. PHP names are case-insensitive
/// and `similarity::normalize` lowercases, so a class and a method of the same word meet
/// constantly: a PHP 4-style constructor is named after its class (`class Header { function
/// header() }`), and Dolibarr has classes `Validate`, `Export`, `Link` beside hundreds of methods
/// `validate`, `export`, `link` — 101 such groups on Dolibarr 24.0.4, each a class and a function,
/// never one entity. Any other kind in the group still conflicts.
fn is_expected_php_declaration_group<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    group
        .into_iter()
        .all(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "PhpClass" || k == "PhpSymbol"))
}

/// RFC 0148: a same-name-different-kind group drawn **only** from a compiled type's own
/// declaration kinds — `Custom("BinaryType")`, `Custom("BinaryMethod")`, `Custom("BinaryField")` —
/// is an expected, non-conflicting co-existence, the same narrowing
/// [`is_expected_technology_jsmodule_pair`] and [`is_expected_perl_package_symbol_pair`] apply to
/// their own pairs. Like the Perl one, this is mechanically guaranteed rather than merely likely.
///
/// A type is a classifier, a method is behaviour, a field is storage. They are categorically
/// different entities, so a name match between them is never evidence that they are the same thing
/// and a reviewer has nothing to decide. What makes it *unavoidable* is how code is written and
/// compiled:
///
/// - Every C# property `Total` compiles to a backing field plus `get_Total`/`set_Total`, and
///   `similarity::normalize` folds those toward the same token.
/// - Java beans do the same by convention: a `private int count` beside `int count()`.
/// - `.ctor`/`.cctor` normalize to `ctor` across every type in an assembly at once.
/// - A field is routinely named after its own type (`private Interop interop;`).
///
/// Measured on a two-binary workspace (`pdfbox.jar` + `mscorlib.dll`): **258 conflicts, every one
/// of them a method beside a same-named field**, which failed `ekos resolve` by default; widening
/// to include `BinaryType` cleared the last two (`interop`, `assemblyref` — a field named after
/// its type). Left unnarrowed this fails on essentially every real compiled workspace, training
/// users to reach for `--force`, the one outcome that makes the detector worthless.
///
/// `BinaryAssembly` and `ExternalIoBoundary` are deliberately **not** in the set, and neither is
/// any non-binary kind: the exclusion covers only declarations *inside* one type system, so a
/// compiled name colliding with a real `Table`, `Concept` or assembly still surfaces. At least two
/// distinct kinds must be present, so this can never suppress a same-kind group.
fn is_expected_binary_declaration_group<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    const DECLARATION_KINDS: &[&str] = &["BinaryType", "BinaryMethod", "BinaryField"];
    let mut seen: Vec<&str> = Vec::new();
    for obj in group {
        let ObjectKind::Custom(name) = &obj.kind else {
            return false;
        };
        let Some(kind) = DECLARATION_KINDS.iter().find(|k| *k == name) else {
            return false;
        };
        if !seen.contains(kind) {
            seen.push(kind);
        }
    }
    seen.len() >= 2
}

/// RFC 0209: a same-name-different-kind group drawn **only** from Java source declarations —
/// `Custom("JavaType")` and `Custom("JavaMethod")` — is expected, for the reason
/// [`is_expected_binary_declaration_group`] gives for compiled ones: a constructor carries its
/// class's name by the language's own rule, so every class with an explicit constructor would
/// otherwise conflict with itself. Any other kind in the group keeps it a conflict.
fn is_expected_java_declaration_group<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    const DECLARATION_KINDS: &[&str] = &["JavaType", "JavaMethod"];
    let mut seen: Vec<&str> = Vec::new();
    for obj in group {
        let ObjectKind::Custom(name) = &obj.kind else {
            return false;
        };
        let Some(kind) = DECLARATION_KINDS.iter().find(|k| *k == name) else {
            return false;
        };
        if !seen.contains(kind) {
            seen.push(kind);
        }
    }
    seen.len() >= 2
}

/// RFC 0169: a same-name-different-kind group of **only** `Custom("View")` and
/// `Custom("Procedure")` (and, since RFC 0163's triggers, `Custom("Trigger")`) is expected — the narrowing
/// [`is_expected_perl_package_symbol_pair`] applies to its own pair.
///
/// SQL keeps relations and routines in separate namespaces, so a view and a function may share a
/// name, and real schemas do it on purpose: a function named after the view it queries. Found live
/// on LedgerSMB (`employee_search`: one view, two routines), where it was the single conflict in the
/// run and failed `ekos resolve` by default.
///
/// Deliberately narrow. `View` beside `Table` is **not** excluded: views and tables share the
/// relation namespace and cannot both exist under one name in one schema, so that is worth a
/// reviewer's eye. `Table` beside `Procedure` is the same namespace argument but has not been
/// observed, and is not excluded until it is. Any third kind keeps the group a conflict.
///
/// Extended to `Trigger` (RFC 0163, found live on LedgerSMB: 6 conflicts, every one a trigger named
/// after the function it executes — a near-universal convention). Trigger names live in a
/// per-table namespace of their own. The group must still be drawn **only** from `View`,
/// `Procedure` and `Trigger`, with at least two distinct kinds; any `Table` keeps it a conflict.
fn is_expected_sql_namespace_group<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    const KINDS: &[&str] = &["View", "Procedure", "Trigger"];
    let mut seen: Vec<&str> = Vec::new();
    for obj in group {
        let ObjectKind::Custom(name) = &obj.kind else {
            return false;
        };
        let Some(kind) = KINDS.iter().find(|k| *k == name) else {
            return false;
        };
        if !seen.contains(kind) {
            seen.push(kind);
        }
    }
    seen.len() >= 2
}

/// RFC 0147 amendment (b): a same-name group spread over **separate namespaces** — the database,
/// and each programming language's code — is an expected co-existence, provided each namespace's
/// share of the group is unremarkable on its own.
///
/// | Namespace | Kinds | Unremarkable alone when |
/// |---|---|---|
/// | database | `Table`, `View`, `Procedure`, `Trigger` | only tables, or only views/routines/triggers ([`is_expected_sql_namespace_group`]) |
/// | Perl | `PerlPackage`, `PerlSymbol` | any mix ([`is_expected_perl_package_symbol_pair`]) |
/// | PHP | `PhpClass`, `PhpSymbol` | any mix ([`is_expected_php_declaration_group`]) |
/// | Java | `JavaType`, `JavaMethod` | any mix ([`is_expected_java_declaration_group`]) |
/// | application model | `ModelTable` | always (one kind) |
/// | JavaScript, Python, Rust, Elixir | `*Module`, `*Symbol` | one kind only |
///
/// Found live on LedgerSMB: with `lib/` observed beside `sql/`, **16 conflicts, every one Perl
/// beside SQL** — subs wrapping the stored procedure they call (`asset__save`), subs and packages
/// named after tables (`payment`, `workflow`); with `UI/` observed too, JavaScript beside Perl
/// (`initialize`). `ekos resolve` refused to proceed and `--force` hides *every* conflict.
///
/// A name shared across namespaces is not evidence of one entity: a Perl sub and the stored
/// procedure it calls are two things by construction. At least two namespaces must be present, a
/// kind outside the table keeps the group a conflict, and so does anything a namespace would flag
/// on its own (`Table` beside `View`, or a JS module beside a same-named JS symbol).
fn is_expected_cross_namespace_group<'a>(group: impl Iterator<Item = &'a KirObject>) -> bool {
    const LANGUAGES: &[(&str, &[&str])] = &[
        ("perl", &["PerlPackage", "PerlSymbol"]),
        // RFC 0324: a PHP class is often named after its table (`Facture` / `facture`).
        ("php", &["PhpClass", "PhpSymbol"]),
        ("java", &["JavaType", "JavaMethod"]),
        // RFC 0209: the application's own model of a table, read from its code. Beside the
        // database's `Table` of the same name it is the expected pair, not a conflict — RFC 0211
        // compares the two attribute by attribute instead.
        ("appmodel", &["ModelTable"]),
        ("js", &["JsModule", "JsSymbol"]),
        ("python", &["PythonModule", "PythonSymbol"]),
        ("rust", &["RustModule", "RustSymbol"]),
        ("elixir", &["ElixirModule", "ElixirSymbol"]),
        // RFC 0245: an Ossie dataset is named after its table, and a model or metric may share
        // a name with either; the commit-time link compares them instead.
        ("ossie", &["OssieModel", "OssieDataset", "OssieMetric"]),
        // RFC 0256: an application process is named after the table it maintains or the
        // procedure it runs (`C_AcctSchema_Default_Copy`); the interaction map links them.
        ("appdictionary", &["AppProcess"]),
        // RFC 0262 (kept in step with `ekos_recovery::talend_analyzer::KINDS`): a Talend routine
        // is a Java class, and a project's jobs, contexts and
        // connections are often named after the tables they load (fixture B: `customCode` as a
        // `TalendRoutine` in two projects and as the `JavaType` of a copy beside them).
        (
            "talend",
            &[
                "TalendProject",
                "TalendJob",
                "TalendComponent",
                "TalendContext",
                "TalendContextVariable",
                "TalendDbConnection",
                "TalendSchema",
                "TalendRoutine",
                "TalendJoblet",
                "TalendColumnLineage",
            ],
        ),
    ];
    const ROUTINES: &[&str] = &["View", "Procedure", "Trigger"];
    // namespace → distinct kinds seen in it
    let mut seen: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for obj in group {
        let (ns, kind) = match &obj.kind {
            ObjectKind::Table => ("database", "Table".to_string()),
            ObjectKind::Custom(k) if ROUTINES.contains(&k.as_str()) => ("database", k.clone()),
            ObjectKind::Custom(k) => {
                match LANGUAGES.iter().find(|(_, ks)| ks.contains(&k.as_str())) {
                    Some((lang, _)) => (*lang, k.clone()),
                    None => return false,
                }
            }
            _ => return false,
        };
        let kinds = seen.entry(ns).or_default();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    seen.len() >= 2
        && seen.iter().all(|(ns, kinds)| match *ns {
            "database" => {
                let tables = kinds.iter().any(|k| k == "Table");
                let routines = kinds.iter().any(|k| k != "Table");
                tables != routines
            }
            "perl" | "php" | "java" | "ossie" => true,
            _ => kinds.len() == 1,
        })
}

/// Conflict detection over all objects, cross-kind: one normalised name borne by more than one
/// kind, unless the group is one of the expected co-existences.
fn detect_kind_conflicts(objects: &[KirObject]) -> Vec<ConflictReport> {
    let mut by_norm: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, obj) in objects.iter().enumerate() {
        by_norm
            .entry(similarity::normalize(&obj.name))
            .or_default()
            .push(i);
    }

    let mut conflicts = Vec::new();
    for (norm, indices) in &by_norm {
        if indices.len() < 2 {
            continue;
        }
        let first_kind = &objects[indices[0]].kind;
        let has_kind_mismatch = indices[1..].iter().any(|&i| &objects[i].kind != first_kind);
        if has_kind_mismatch {
            if is_expected_technology_jsmodule_pair(indices.iter().map(|&i| &objects[i]))
                || is_expected_perl_package_symbol_pair(indices.iter().map(|&i| &objects[i]))
                || is_expected_php_declaration_group(indices.iter().map(|&i| &objects[i]))
                || is_expected_binary_declaration_group(indices.iter().map(|&i| &objects[i]))
                || is_expected_java_declaration_group(indices.iter().map(|&i| &objects[i]))
                || is_expected_sql_namespace_group(indices.iter().map(|&i| &objects[i]))
                || is_expected_cross_namespace_group(indices.iter().map(|&i| &objects[i]))
            {
                continue;
            }
            let ids: Vec<KirId> = indices.iter().map(|&i| objects[i].id).collect();
            let kinds: Vec<String> = indices
                .iter()
                .map(|&i| format!("{}", objects[i].kind))
                .collect();
            conflicts.push(ConflictReport {
                kind: ConflictKind::SameNameDifferentKind,
                ids,
                description: format!("'{norm}' appears as multiple kinds: {}", kinds.join(", ")),
            });
        }
    }
    conflicts
}

/// Resolution candidates grouped by (kind, first 3 chars of the normalised name).
fn candidate_blocks(objects: &[KirObject]) -> HashMap<(String, String), Vec<usize>> {
    //
    // A `Custom(_)` kind that is *structurally keyed* (`ekos_kir::custom_kinds`) is never a
    // resolution candidate — each instance is already identified by a file path / manifest
    // dir / (source, index), so no two distinct instances can be the same real-world entity.
    // Without the exclusion, instances of one kind share a long name prefix that scores high
    // on Jaro-Winkler and `structural_score`'s same-kind `1.0` fallback (no `columns`
    // property) adds a flat +0.3 floor, collapsing a whole book / crate graph / module tree
    // into one canonical object (RFC 0024's Section case: 8,624 raw objects → 120, devlog 27).
    // The registry has the per-kind key and RFC for all ~18 keyed kinds.
    //
    // `Custom("Concept")` (RFC 0026) is the mirror image — two mentions of one concept across
    // documents *should* merge — so it is `structurally_keyed: false`. What is excluded is a
    // degenerate *name*: one word or under `MIN_CONCEPT_NAME_CHARS` ("data", "the API"). A
    // concrete concept ("Data Replication") blocks normally and must clear the stricter
    // `CONCEPT_MERGE_THRESHOLD` to actually merge.
    let mut blocks: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, obj) in objects.iter().enumerate() {
        // RFC 0135 Part D — the exclusion set is derived from the single
        // `ekos_kir::custom_kinds` registry (`structurally_keyed == true`), never a literal
        // list maintained here. That is deliberate: the old inline list was rediscovered live
        // ~13 times — Section (RFC 0024, devlog 27), TransformNode (0027), Rust/Python
        // symbols+modules (0041/0038), Crate (0042, 39→1), Claim + ArchitectureGap (0065,
        // proactive), Elixir/JS symbols+modules (0081/0085, an 18× duplicated SameAs found by
        // reading a real entity page), Document (0023, two real README.md). Each kind's
        // structural key and RFC live in the registry. A `recovery`/`semantic` coverage test
        // fails CI if a new `Custom` kind an analyzer emits is missing from it.
        if matches!(&obj.kind, ObjectKind::Custom(k) if ekos_kir::custom_kinds::is_structurally_keyed(k))
        {
            continue;
        }
        // RFC 0211: an object read from a live catalog is keyed by (database, owner, name), and
        // the catalog is the authority the code's claims are compared against. Merging it into a
        // same-named table recovered from a script would erase exactly the difference the
        // code ↔ database conflicts report; two owners' tables of one name are two tables.
        if obj.properties.get("origin").and_then(|v| v.as_str()) == Some("live") {
            continue;
        }
        // RFC 0325: a dbt object is not an identity question. A model is keyed by its file in its
        // project; a `source` declares a relation something else defines. Compiling a generated
        // pipeline into the ledger made 245 of Dolibarr's 246 identity candidates silver models
        // and source declarations paired with each other and with the scripts' tables
        // (`llx_facture = llx_facturedet`), all for a person to reject.
        if obj.properties.contains_key("dbt_kind") {
            continue;
        }
        let norm = similarity::normalize(&obj.name);
        if matches!(&obj.kind, ObjectKind::Custom(k) if k == "Concept")
            && (norm.split_whitespace().count() < MIN_CONCEPT_NAME_WORDS
                || norm.chars().count() < MIN_CONCEPT_NAME_CHARS)
        {
            continue;
        }
        let prefix: String = norm.chars().take(3).collect();
        blocks
            .entry((format!("{}", obj.kind), prefix))
            .or_default()
            .push(i);
    }
    blocks
}

impl IdentityResolver for DefaultResolver {
    fn resolve(&self, graph: &KirGraph) -> ResolutionResult {
        let objects = &graph.objects;
        let n = objects.len();
        let mut stats = ResolutionStats {
            candidates_evaluated: n,
            ..Default::default()
        };

        if n < 2 {
            return ResolutionResult {
                stats,
                ..Default::default()
            };
        }

        let conflicts = detect_kind_conflicts(objects);
        let blocks = candidate_blocks(objects);

        // ── Pairwise scoring within blocks → Union-Find ───────────────────────
        let mut uf = UnionFind::new(n);
        let mut max_score_per_idx = vec![0.0f32; n];

        for indices in blocks.values() {
            if indices.len() < 2 {
                continue;
            }
            for a in 0..indices.len() {
                for b in (a + 1)..indices.len() {
                    let i = indices[a];
                    let j = indices[b];
                    stats.pairs_compared += 1;
                    let score = self.score(&objects[i], &objects[j]);
                    // Blocks are keyed by kind, so both sides share one threshold.
                    if score.combined >= self.threshold_for(&objects[i]) {
                        uf.union(i, j);
                        max_score_per_idx[i] = max_score_per_idx[i].max(score.combined);
                        max_score_per_idx[j] = max_score_per_idx[j].max(score.combined);
                    }
                }
            }
        }

        // ── Collect merge groups ──────────────────────────────────────────────
        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..n {
            groups.entry(uf.find(i)).or_default().push(i);
        }

        let mut proposals = Vec::new();
        for (root, members) in groups {
            if members.len() < 2 {
                continue;
            }
            let canonical = &objects[root];
            let confidence = members
                .iter()
                .map(|&i| max_score_per_idx[i])
                .fold(0.0f32, f32::max);
            let canonical_norm = similarity::normalize(name_for_similarity(canonical));
            let exact_name_match = members.iter().all(|&i| {
                similarity::normalize(name_for_similarity(&objects[i])) == canonical_norm
            });
            proposals.push(MergeProposal {
                canonical_id: canonical.id,
                canonical_name: canonical.name.clone(),
                canonical_kind: canonical.kind.clone(),
                source_ids: members.iter().map(|&i| objects[i].id).collect(),
                confidence,
                exact_name_match,
            });
            stats.merges_proposed += 1;
        }

        stats.conflicts_detected = conflicts.len();
        ResolutionResult {
            proposals,
            conflicts,
            stats,
        }
    }
}

/// The name text `DefaultResolver::score` compares for the name-similarity term (RFC 0060).
///
/// `Table` objects from SQL DDL recovery are named with their full schema/database qualifier
/// (`plausible_events_db.imported_visitors`, `public.setup_help_emails`) — every table in the
/// same source shares that qualifier, so comparing full names lets Jaro-Winkler's prefix bonus
/// count that shared, uninformative text as if it were evidence of similarity (confirmed on real
/// `analytics/` data: `plausible_events_db.imported_visitors` vs.
/// `plausible_events_db.imported_browsers` scores 0.9507 name-similarity on the full qualified
/// name vs. 0.8905 on `imported_visitors`/`imported_browsers` alone — enough of a gap to flip a
/// merge decision at the 0.90 threshold). The same shape `unrelated_documents_sharing_a_folder_prefix_do_not_all_merge`'s
/// doc comment already named for file paths ("block on the file basename rather than the full
/// relative path") — this is that fix, scoped to `Table`'s dotted schema-qualifier convention
/// specifically, not applied to `Document`/other path-shaped names (which use `/`, not a
/// database-style `schema.table` dot, and where the fix already came from the threshold change).
/// Compares only the portion after the last `.` for `Table` objects with a qualifier; every other
/// kind, and unqualified table names, are unaffected.
/// Whether an object carries table rows to compare (a table read from a document).
fn has_rows(o: &KirObject) -> bool {
    similarity::row_cell_tokens(o).is_some()
}

pub(crate) fn name_for_similarity(obj: &KirObject) -> &str {
    if obj.kind == ObjectKind::Table
        && !obj.name.contains('/')
        && let Some((_, local)) = obj.name.rsplit_once('.')
        && !local.is_empty()
    {
        return local;
    }
    // `Custom("Issue")`/`Custom("PullRequest")` (RFC 0020) are named
    // `"{owner}/{repo}#{number}: {title}"` (`github_analyzer.rs`) — every
    // item in one repo shares the `"{owner}/{repo}#"` prefix, and unlike
    // `Table`'s schema qualifier this one also swallows the number, so it's
    // proportionally much longer relative to a typical short PR title.
    // Confirmed live (RFC 0062, `analytics/`): comparing full names collapsed
    // 1,533 of 1,600 real, completely unrelated GitHub items — dependency
    // bumps, CI tweaks, unrelated features — into a single identity at
    // confidence 1.00. Strip everything through the first `": "` after the
    // first `#`, leaving just the title (which may itself contain `": "`
    // later, e.g. `"time-on-page: imported_pages new columns"` — only the
    // *first* separator, the number/title boundary, is stripped).
    if matches!(&obj.kind, ObjectKind::Custom(k) if k == "Issue" || k == "PullRequest")
        && let Some(hash_pos) = obj.name.find('#')
        && let Some(sep_pos) = obj.name[hash_pos..].find(": ")
    {
        return &obj.name[hash_pos + sep_pos + 2..];
    }
    &obj.name
}

// ── Structural similarity ───────────────────────────────────────────────────

/// Structural similarity between two objects, used as the 30% non-name term in
/// `DefaultResolver::score`.
///
/// Objects of different `ObjectKind` never match. When both objects carry a
/// `properties["columns"]` array (as SQL-derived `KirObject`s from
/// `parse_ddl_structural` do), structural similarity is the Jaccard overlap of
/// their column-name sets — two tables with almost no columns in common (e.g.
/// `Employees` vs. `EmployeeTerritories`) score near 0 here even when their
/// names are similar, which is what keeps `DefaultResolver` from merging
/// genuinely distinct tables that merely share a name prefix. When column data
/// isn't available for one or both objects (e.g. hand-built `KirObject`s in
/// tests, or non-table kinds), this falls back to the same-kind-only signal
/// (1.0) that was this function's entire behavior before column-overlap
/// scoring was added — so name similarity alone still drives merging in that
/// case, exactly as before.
fn structural_score(a: &KirObject, b: &KirObject) -> f32 {
    if a.kind != b.kind {
        return 0.0;
    }
    if let (Some(cols_a), Some(cols_b)) = (similarity::column_names(a), similarity::column_names(b))
        && !cols_a.is_empty()
        && !cols_b.is_empty()
    {
        return similarity::jaccard(&cols_a, &cols_b);
    }
    // PDF/DOCX-derived `Table` objects (`local_docs_analyzer.rs`) have no `columns` property,
    // but do carry real row content — use it the same way, before falling back to the "no
    // structural signal" floor below.
    if let (Some(rows_a), Some(rows_b)) = (
        similarity::row_cell_tokens(a),
        similarity::row_cell_tokens(b),
    ) {
        return similarity::jaccard(&rows_a, &rows_b);
    }
    1.0
}

// ── Union-Find ────────────────────────────────────────────────────────────────

struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            rank: vec![0; n],
        }
    }

    fn find(&mut self, x: usize) -> usize {
        if self.parent[x] != x {
            self.parent[x] = self.find(self.parent[x]);
        }
        self.parent[x]
    }

    fn union(&mut self, x: usize, y: usize) {
        let rx = self.find(x);
        let ry = self.find(y);
        if rx == ry {
            return;
        }
        match self.rank[rx].cmp(&self.rank[ry]) {
            std::cmp::Ordering::Less => self.parent[rx] = ry,
            std::cmp::Ordering::Greater => self.parent[ry] = rx,
            std::cmp::Ordering::Equal => {
                self.parent[ry] = rx;
                self.rank[rx] += 1;
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_kir::{KirGraph, KirObject, ObjectKind};

    fn make_graph(pairs: &[(&str, ObjectKind)]) -> KirGraph {
        let mut g = KirGraph::new();
        for (name, kind) in pairs {
            g.add_object(KirObject::new(*name, kind.clone()));
        }
        g
    }

    #[test]
    fn empty_graph_returns_empty() {
        let g = KirGraph::new();
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.proposals.is_empty());
        assert!(result.conflicts.is_empty());
        assert_eq!(result.stats.candidates_evaluated, 0);
    }

    #[test]
    fn single_object_no_merge() {
        let g = make_graph(&[("Customer", ObjectKind::Table)]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.proposals.is_empty());
    }

    #[test]
    fn exact_case_difference_proposes_merge() {
        let g = make_graph(&[
            ("Customer", ObjectKind::Table),
            ("customer", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.proposals.len(), 1, "expected one merge proposal");
        assert_eq!(result.proposals[0].source_ids.len(), 2);
        assert!((result.proposals[0].confidence - 1.0).abs() < 1e-3);
    }

    #[test]
    fn plural_singular_proposes_merge() {
        let g = make_graph(&[("orders", ObjectKind::Table), ("order", ObjectKind::Table)]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "expected merge of 'orders' and 'order'"
        );
        assert!(result.proposals[0].confidence > 0.85);
    }

    #[test]
    fn underscore_variant_proposes_merge() {
        let g = make_graph(&[
            ("customer_table", ObjectKind::Table),
            ("customer", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "expected merge after suffix stripping"
        );
    }

    #[test]
    fn dissimilar_names_no_merge() {
        let g = make_graph(&[
            ("orders", ObjectKind::Table),
            ("products", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "orders and products must not merge"
        );
    }

    fn table_with_columns(name: &str, columns: &[&str]) -> KirObject {
        let cols: Vec<serde_json::Value> = columns
            .iter()
            .map(|c| serde_json::json!({"name": c, "data_type": "text"}))
            .collect();
        KirObject::new(name, ObjectKind::Table)
            .with_property("columns", serde_json::Value::Array(cols))
    }

    #[test]
    fn prefix_sharing_tables_with_disjoint_columns_do_not_merge() {
        // Regression test: "orders" and "order_items" share a name prefix (high
        // Jaro-Winkler score) but are genuinely different tables with almost no
        // column overlap — must not merge. This is the false-positive merge an
        // integration test against a real schema (Northwind: Employees vs.
        // EmployeeTerritories, Customers vs. CustomerDemographics) caught.
        let mut g = KirGraph::new();
        g.add_object(table_with_columns(
            "orders",
            &["id", "customer_id", "order_date"],
        ));
        g.add_object(table_with_columns(
            "order_items",
            &["id", "order_id", "product_id", "quantity"],
        ));
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "orders and order_items share almost no columns and must not merge"
        );
    }

    #[test]
    fn similar_names_with_overlapping_columns_still_merge() {
        // Real near-duplicates (same entity observed from two sources) still merge
        // when their columns substantially overlap, not just their names.
        let mut g = KirGraph::new();
        g.add_object(table_with_columns(
            "customer",
            &["id", "name", "email", "created_at"],
        ));
        g.add_object(table_with_columns(
            "customers",
            &["id", "name", "email", "created_at"],
        ));
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "customer/customers with identical columns should still merge"
        );
    }

    // ── RFC 0060: real over-merges found live against analytics/ (Plausible Analytics) ─────

    #[test]
    fn real_clickhouse_imported_tables_do_not_merge() {
        // Real bug (devlog_59/60): 6 genuinely distinct ClickHouse `imported_*` tables share an
        // 8-column "spine" plus one or two distinguishing columns each. Real column data, real
        // names, read directly from `analytics/priv/ingest_repo/structure.sql`.
        let mut g = KirGraph::new();
        g.add_object(table_with_columns(
            "plausible_events_db.imported_visitors",
            &[
                "site_id",
                "date",
                "visitors",
                "pageviews",
                "bounces",
                "visits",
                "visit_duration",
                "import_id",
            ],
        ));
        g.add_object(table_with_columns(
            "plausible_events_db.imported_browsers",
            &[
                "site_id",
                "date",
                "browser",
                "visitors",
                "visits",
                "visit_duration",
                "bounces",
                "import_id",
                "pageviews",
                "browser_version",
            ],
        ));
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "imported_visitors and imported_browsers are genuinely distinct real tables — got: {:?}",
            result.proposals
        );
    }

    #[test]
    fn real_postgres_email_template_tables_do_not_merge() {
        // Real bug (devlog_60): found the moment RFC 0059 made the real Postgres schema
        // parseable for the first time — `setup_help_emails`/`setup_success_emails` have
        // *identical* real columns (both track when one email type was sent), differing only by
        // name. No column-overlap signal can ever distinguish these; the fix has to come from
        // requiring higher name similarity too, which raising the threshold does here (name
        // similarity between "setup help emails"/"setup success emails" alone isn't high enough
        // to clear 0.90 combined with even a perfect 1.0 structural score).
        let mut g = KirGraph::new();
        g.add_object(table_with_columns(
            "public.setup_help_emails",
            &["id", "site_id", "timestamp"],
        ));
        g.add_object(table_with_columns(
            "public.setup_success_emails",
            &["id", "site_id", "timestamp"],
        ));
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "setup_help_emails and setup_success_emails are genuinely distinct real tables despite \
             identical columns — got: {:?}",
            result.proposals
        );
    }

    #[test]
    fn real_distinct_contributors_with_similar_names_do_not_merge() {
        // Real bug (devlog_60): `Niklas Hambüchen <mail@nh2.me>` and `Niklaas Baudet von
        // Gersdorff <me@niklaas.eu>` are two genuinely different real contributors (confirmed via
        // `git log --author`) that the old 0.85 threshold merged, silently dropping the second
        // person's identity and commit from the ledger under their own name.
        let g = make_graph(&[
            ("Niklas Hambüchen", ObjectKind::Person),
            ("Niklaas Baudet von Gersdorff", ObjectKind::Person),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "two different real contributors with similar names must not merge — got: {:?}",
            result.proposals
        );
    }

    #[test]
    fn real_same_contributor_under_different_git_names_still_merges() {
        // The other side of the same fix: legitimate same-person merges (nickname/nested-name
        // variants of one real git author) found in the same `analytics/` resolve run must keep
        // working after raising the threshold, not just the false positives going away.
        let g = make_graph(&[
            ("RobertJoonas", ObjectKind::Person),
            ("Robert", ObjectKind::Person),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "RobertJoonas and Robert are the same real contributor and should still merge"
        );
    }

    #[test]
    fn exact_name_match_true_for_identical_normalized_names() {
        // Same literal name (case/whitespace variants only) — unambiguous, safe to auto-merge.
        let g = make_graph(&[
            ("Customer", ObjectKind::Table),
            ("customer", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.proposals.len(), 1);
        assert!(
            result.proposals[0].exact_name_match,
            "identical-after-normalization names must be flagged exact"
        );
    }

    #[test]
    fn exact_name_match_false_for_the_rfc_0060_known_good_fuzzy_merges() {
        // RFC 0060's own known-correct merges (RobertJoonas/Robert, and the same shape for
        // Adam Rutkowski/Adam, Vini Brasil/Vinicius Brasil) are all real, legitimate merges — but
        // none of them share a literal identical normalized name. They must still be *proposed*
        // (this RFC does not change scoring/threshold behavior), just flagged fuzzy rather than
        // exact, so `ekos compile` sends them to review instead of silently auto-merging them.
        let g = make_graph(&[
            ("RobertJoonas", ObjectKind::Person),
            ("Robert", ObjectKind::Person),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.proposals.len(), 1);
        assert!(
            !result.proposals[0].exact_name_match,
            "a real nickname/variant merge is not a literal name match and must be flagged fuzzy"
        );
    }

    #[test]
    fn exact_name_match_false_for_rfc_0060_residual_known_wrong_pairs() {
        // RFC 0060's own documented residual: these 3 real pairs still incorrectly clear the 0.90
        // threshold (no confidence cutoff separates them from the known-good fuzzy merges above —
        // that's RFC 0060's core finding). RFC 0063's fix is not to reject these at scoring time
        // (out of scope, unchanged) but to ensure none of them are exact matches, so they get
        // routed to review instead of silently, irreversibly merged.
        for (name_a, name_b, kind) in [
            (
                "Build Private Images GHCR",
                "Build Public Images GHCR",
                ObjectKind::Custom("Pipeline".into()),
            ),
            (
                "Tracker CI",
                "Tracker script update",
                ObjectKind::Custom("Pipeline".into()),
            ),
            (
                // A shared prefix (as the real RFC 0060 pair had) is required for both to land in
                // the same `(kind, first-3-normalized-chars)` block — the differing part is only
                // in the tail. `Custom("Pipeline")` here: a non-structurally-keyed kind that
                // *does* reach comparison. Not `Document`/`Page` — both became structurally-keyed
                // (RFC 0135 Part D registry) and would never reach comparison at all, which is a
                // different guarantee than this test's own (RFC 0060's exact-match flag on a pair
                // that *does* get compared).
                "docs localization ua inspector readme",
                "docs localization ref inspector readme",
                ObjectKind::Custom("Pipeline".into()),
            ),
        ] {
            let g = make_graph(&[(name_a, kind.clone()), (name_b, kind.clone())]);
            let result = DefaultResolver::new().resolve(&g);
            // RFC 0224: they differ by a whole word (private/public, CI/script update, ua/ref),
            // so they are no longer proposed at all — and never as an exact match.
            assert!(
                result.proposals.iter().all(|p| !p.exact_name_match),
                "'{name_a}'/'{name_b}' must not be flagged as an exact match"
            );
            assert!(
                result.proposals.is_empty(),
                "'{name_a}'/'{name_b}' differ by a whole word and are not a candidate (RFC 0224)"
            );
        }
    }

    #[test]
    fn exact_name_match_false_for_a_transitively_chained_mixed_group() {
        // Union-Find is transitive: if A-B is exact and B-C is fuzzy, A/B/C can land in one group
        // even though A-C alone might not score above threshold. Such a group must be
        // conservatively treated as fuzzy as a whole — auto-merging it would silently include the
        // unsafe fuzzy link.
        let g = make_graph(&[
            ("Robert", ObjectKind::Person),
            ("robert", ObjectKind::Person), // exact match to "Robert" after normalization
            ("RobertJoonas", ObjectKind::Person), // fuzzy match, chains the group together
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "all three should union into one group"
        );
        assert_eq!(result.proposals[0].source_ids.len(), 3);
        assert!(
            !result.proposals[0].exact_name_match,
            "a group containing any fuzzy pairwise link must not be flagged exact"
        );
    }

    #[test]
    fn name_for_similarity_strips_schema_qualifier_for_tables() {
        let a = KirObject::new("plausible_events_db.imported_visitors", ObjectKind::Table);
        assert_eq!(name_for_similarity(&a), "imported_visitors");
    }

    #[test]
    fn name_for_similarity_leaves_unqualified_table_names_untouched() {
        let a = KirObject::new("orders", ObjectKind::Table);
        assert_eq!(name_for_similarity(&a), "orders");
    }

    #[test]
    fn name_for_similarity_does_not_strip_non_table_kinds() {
        // Document names are file paths ("test/priv/README.md") — the last-`.` heuristic must
        // not fire for them (it would leave just the extension, e.g. "md").
        let a = KirObject::new("test/priv/README.md", ObjectKind::Custom("Document".into()));
        assert_eq!(name_for_similarity(&a), "test/priv/README.md");
    }

    #[test]
    fn name_for_similarity_does_not_strip_a_table_name_containing_a_slash() {
        // Belt and suspenders: a `Table` name that happens to look like a path (defensive —
        // no real analyzer produces this today) must not be misread as `schema.table`.
        let a = KirObject::new("path/to/file.sql", ObjectKind::Table);
        assert_eq!(name_for_similarity(&a), "path/to/file.sql");
    }

    #[test]
    fn name_for_similarity_strips_owner_repo_number_prefix_for_github_items() {
        let pr = KirObject::new(
            "plausible/analytics#5158: time-on-page: `imported_pages` new columns",
            ObjectKind::Custom("PullRequest".into()),
        );
        assert_eq!(
            name_for_similarity(&pr),
            "time-on-page: `imported_pages` new columns"
        );
        let issue = KirObject::new(
            "plausible/analytics#3828: Shield: Country Rules",
            ObjectKind::Custom("Issue".into()),
        );
        assert_eq!(name_for_similarity(&issue), "Shield: Country Rules");
    }

    #[test]
    fn real_github_pull_requests_do_not_all_merge_into_one_identity() {
        // Real bug (RFC 0062): comparing full `"owner/repo#number: title"` names collapsed
        // 1,533 of 1,600 real, completely unrelated GitHub items fetched live from
        // `plausible/analytics` into one identity at confidence 1.00 — every item shares the
        // `"plausible/analytics#"` prefix, inflating Jaro-Winkler regardless of how different
        // the real titles are.
        let g = make_graph(&[
            (
                "plausible/analytics#5158: time-on-page: `imported_pages` new columns",
                ObjectKind::Custom("PullRequest".into()),
            ),
            (
                "plausible/analytics#6527: Bump fast-uri from 3.0.6 to 3.1.4 in /assets",
                ObjectKind::Custom("PullRequest".into()),
            ),
            (
                "plausible/analytics#5469: remove salts logs",
                ObjectKind::Custom("PullRequest".into()),
            ),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "three genuinely unrelated real PRs must not merge just because they share the \
             owner/repo# prefix — got: {:?}",
            result.proposals
        );
    }

    #[test]
    fn different_kind_same_name_conflict() {
        let g = make_graph(&[
            ("customer", ObjectKind::Table),
            ("customer", ObjectKind::Entity),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
        assert_eq!(
            result.conflicts[0].kind,
            ConflictKind::SameNameDifferentKind
        );
    }

    #[test]
    fn newly_added_object_kind_participates_in_conflict_detection() {
        // AD-001: a new ObjectKind variant (Person) is just as subject to conflict
        // detection as any pre-existing kind — cheap insurance against an
        // exhaustive match being added to this crate later that forgets a variant.
        let g = make_graph(&[("alice", ObjectKind::Person), ("alice", ObjectKind::Table)]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
        assert_eq!(
            result.conflicts[0].kind,
            ConflictKind::SameNameDifferentKind
        );
    }

    /// Regression test for a real false-positive conflict found live against `pdf-reader`'s real
    /// whole-project ledger (RFC 0093): `react` real-compiles as both a `Custom("Technology")`
    /// (`package_json_analyzer.rs`, declared dependency) and a `Custom("JsModule")`
    /// (`javascript_analyzer.rs`, real `import` specifier) — an expected, legitimate co-existence
    /// for *every* real JS/TS dependency that's both declared and imported, not a genuine
    /// ambiguity. Before the fix, this fired on every one of them, and `ekos resolve` (no
    /// `--force`) refuses to proceed at all when any conflict exists.
    #[test]
    fn technology_and_bare_specifier_jsmodule_sharing_a_name_do_not_conflict() {
        let g = make_graph(&[
            ("react", ObjectKind::Custom("Technology".to_string())),
            ("react", ObjectKind::Custom("JsModule".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.conflicts.is_empty(),
            "a declared Technology and an imported bare-specifier JsModule sharing a name is \
             expected, not a conflict — got: {:?}",
            result.conflicts
        );
    }

    #[test]
    fn a_third_kind_mixed_into_the_technology_jsmodule_group_still_conflicts() {
        // The exclusion is exactly `{Technology, JsModule}` — any other kind sharing the name
        // stays a genuine, worth-flagging surprise.
        let g = make_graph(&[
            ("utils", ObjectKind::Custom("Technology".to_string())),
            ("utils", ObjectKind::Custom("JsModule".to_string())),
            ("utils", ObjectKind::Custom("PythonModule".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
    }

    /// Regression test for a real false-positive conflict found live against LedgerSMB's 272
    /// Perl packages (RFC 0147): `use Template;` (Template Toolkit) compiles to a
    /// RFC 0324: `class Validate` beside `function validate` (and a JavaScript `validate`) is not a
    /// conflict; a `Table` named like them still is.
    #[test]
    fn a_php_class_and_function_of_one_name_do_not_conflict() {
        let php = |name: &str, kind: &str| KirObject::new(name, ObjectKind::Custom(kind.into()));
        let expected = [
            php("Validate", "PhpClass"),
            php("validate", "PhpSymbol"),
            php("validate", "PhpSymbol"),
            php("validate", "JsSymbol"),
        ];
        assert!(detect_kind_conflicts(&expected).is_empty());
        let mut with_table = expected.to_vec();
        with_table.push(KirObject::new("validate", ObjectKind::Table));
        with_table.push(KirObject::new(
            "validate",
            ObjectKind::Custom("View".into()),
        ));
        assert_eq!(detect_kind_conflicts(&with_table).len(), 1);
    }

    /// `Custom("PerlPackage")` while `sub template` compiles to a `Custom("PerlSymbol")`, and
    /// `normalize` lowercases both to `template`. A namespace and a function inside one are
    /// categorically different entities, so there is nothing for a reviewer to decide — but
    /// before this exclusion it was the single conflict in the run, and `ekos resolve` (no
    /// `--force`) refuses to proceed at all when any conflict exists.
    #[test]
    fn a_perl_package_and_a_perl_sub_sharing_a_name_do_not_conflict() {
        let g = make_graph(&[
            ("Template", ObjectKind::Custom("PerlPackage".to_string())),
            ("template", ObjectKind::Custom("PerlSymbol".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.conflicts.is_empty(),
            "a Perl package and a same-named sub is expected, not a conflict — got: {:?}",
            result.conflicts
        );
    }

    /// RFC 0209: a Java class and its own constructor share a name by the language's rule.
    #[test]
    fn a_java_type_and_its_constructor_do_not_conflict() {
        let g = make_graph(&[
            ("MInvoice", ObjectKind::Custom("JavaType".to_string())),
            ("MInvoice", ObjectKind::Custom("JavaMethod".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.conflicts.is_empty(), "{:?}", result.conflicts);
    }

    /// RFC 0209: the application model's `C_Invoice` beside the database's `c_invoice` is the
    /// pair RFC 0211 compares, not an identity conflict.
    #[test]
    fn a_model_table_beside_the_database_table_does_not_conflict() {
        let g = make_graph(&[
            ("C_Invoice", ObjectKind::Custom("ModelTable".to_string())),
            ("c_invoice", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.conflicts.is_empty(), "{:?}", result.conflicts);
    }

    /// RFC 0256: an application process named after its table or its procedure is expected.
    #[test]
    fn an_application_process_beside_its_table_or_procedure_does_not_conflict() {
        for other in [
            ObjectKind::Table,
            ObjectKind::Custom("Procedure".to_string()),
        ] {
            let g = make_graph(&[
                (
                    "C_AcctSchema_Default_Copy",
                    ObjectKind::Custom("AppProcess".to_string()),
                ),
                ("C_ACCTSCHEMA_DEFAULT_COPY", other),
            ]);
            let result = DefaultResolver::new().resolve(&g);
            assert!(result.conflicts.is_empty(), "{:?}", result.conflicts);
        }
    }

    /// RFC 0211: a table read from the live catalog never merges — not with the script's table
    /// of the same name, not with another owner's — while two scripted twins still do.
    #[test]
    fn a_live_catalog_table_is_never_a_merge_candidate() {
        let live = |name: &str| {
            KirObject::new(name, ObjectKind::Table)
                .with_property("origin", serde_json::json!("live"))
        };
        let mut g = KirGraph::new();
        for o in [
            live("C_INVOICE"),
            live("C_INVOICE"),
            KirObject::new("c_invoice", ObjectKind::Table),
            KirObject::new("C_Invoice", ObjectKind::Table),
        ] {
            g.add_object(o);
        }
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.proposals.len(), 1, "{:?}", result.proposals);
        let scripted: Vec<KirId> = g.objects[2..].iter().map(|o| o.id).collect();
        assert_eq!(result.proposals[0].source_ids.len(), 2);
        assert!(
            result.proposals[0]
                .source_ids
                .iter()
                .all(|id| scripted.contains(id))
        );
    }

    /// RFC 0325: dbt models and source declarations are never candidates, with each other or with
    /// a script's table; two scripted twins still merge.
    #[test]
    fn a_dbt_model_or_source_is_never_a_candidate() {
        let dbt = |name: &str, kind: &str| {
            KirObject::new(name, ObjectKind::Table)
                .with_property("dbt_kind", serde_json::json!(kind))
        };
        let mut g = KirGraph::new();
        for o in [
            dbt("llx_facture", "source"),
            dbt("llx_facturedet", "source"),
            dbt("dolibarr__llx_facture", "model"),
            dbt("dolibarr__llx_facturedet", "model"),
            KirObject::new("llx_facture", ObjectKind::Table),
            KirObject::new("LLX_FACTURE", ObjectKind::Table),
        ] {
            g.add_object(o);
        }
        let result = DefaultResolver::new().resolve(&g);
        let scripted: Vec<KirId> = g.objects[4..].iter().map(|o| o.id).collect();
        assert_eq!(result.proposals.len(), 1, "{:?}", result.proposals);
        assert!(
            result.proposals[0]
                .source_ids
                .iter()
                .all(|id| scripted.contains(id))
        );
    }

    /// RFC 0209: the narrowing is exact — a Java type beside an unrelated kind still conflicts.
    #[test]
    fn a_java_type_beside_a_declared_technology_still_conflicts() {
        let g = make_graph(&[
            ("Invoice", ObjectKind::Custom("JavaType".to_string())),
            ("Invoice", ObjectKind::Custom("JavaMethod".to_string())),
            ("invoice", ObjectKind::Custom("Technology".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
    }

    /// RFC 0262, found live on fixture B: the routine `customCode` in two Talend projects and
    /// the Java class of a copy of it beside them.
    #[test]
    fn a_talend_routine_and_its_java_class_do_not_conflict() {
        let g = make_graph(&[
            (
                "customCode",
                ObjectKind::Custom("TalendRoutine".to_string()),
            ),
            (
                "customCode",
                ObjectKind::Custom("TalendRoutine".to_string()),
            ),
            ("customCode", ObjectKind::Custom("JavaType".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.conflicts.is_empty(), "{:?}", result.conflicts);
        // A Talend job beside an unrelated kind still conflicts.
        let g = make_graph(&[
            ("jLoad", ObjectKind::Custom("TalendJob".to_string())),
            ("jload", ObjectKind::Custom("Technology".to_string())),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
    }

    /// RFC 0169, found live on LedgerSMB: the view `employee_search` and two functions named
    /// `employee_search` (the routines that query it). SQL keeps relations and routines in separate
    /// namespaces, so this is legal and common; before the narrowing it was the single conflict in
    /// the run and failed `ekos resolve`.
    #[test]
    fn a_view_and_a_same_named_routine_do_not_conflict() {
        let g = make_graph(&[
            ("employee_search", ObjectKind::Custom("View".to_string())),
            (
                "employee_search",
                ObjectKind::Custom("Procedure".to_string()),
            ),
            (
                "employee_search",
                ObjectKind::Custom("Procedure".to_string()),
            ),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(result.conflicts.is_empty(), "{:?}", result.conflicts);
    }

    /// RFC 0163, found live on LedgerSMB (6 conflicts): a trigger named after the function it runs
    /// — `trigger_workflow_user` executing `trigger_workflow_user()` — is a near-universal
    /// PostgreSQL convention. Trigger names live in a per-table namespace of their own.
    #[test]
    fn a_trigger_named_after_its_function_does_not_conflict() {
        let g = make_graph(&[
            (
                "trigger_workflow_user",
                ObjectKind::Custom("Trigger".to_string()),
            ),
            (
                "trigger_workflow_user",
                ObjectKind::Custom("Procedure".to_string()),
            ),
            (
                "trigger_workflow_user",
                ObjectKind::Custom("Procedure".to_string()),
            ),
        ]);
        assert!(DefaultResolver::new().resolve(&g).conflicts.is_empty());
        // A trigger beside a same-named table is still a surprise worth a reviewer's eye.
        let g = make_graph(&[
            ("audit", ObjectKind::Custom("Trigger".to_string())),
            ("audit", ObjectKind::Table),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
    }

    /// A view and a table share SQL's relation namespace — they cannot both exist under one name in
    /// one schema — so that pair still surfaces, as does any third kind mixed in.
    #[test]
    fn a_view_beside_a_same_named_table_still_conflicts() {
        let g = make_graph(&[
            ("periods", ObjectKind::Custom("View".to_string())),
            ("periods", ObjectKind::Table),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
        let g = make_graph(&[
            ("periods", ObjectKind::Custom("View".to_string())),
            ("periods", ObjectKind::Custom("Procedure".to_string())),
            ("periods", ObjectKind::Table),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
    }

    /// Regression for the 16 LedgerSMB conflicts once `lib/` was observed beside `sql/`: Perl subs
    /// and packages named like the procedures, views and tables they use.
    #[test]
    fn perl_code_beside_same_named_database_objects_does_not_conflict() {
        for group in [
            vec![
                ("asset__save", ObjectKind::Custom("PerlSymbol".to_string())),
                ("asset__save", ObjectKind::Custom("Procedure".to_string())),
            ],
            vec![
                ("payment", ObjectKind::Table),
                ("payment", ObjectKind::Custom("PerlSymbol".to_string())),
            ],
            vec![
                ("Template", ObjectKind::Custom("PerlPackage".to_string())),
                ("template", ObjectKind::Custom("PerlSymbol".to_string())),
                ("template", ObjectKind::Table),
            ],
            vec![
                ("employee__search", ObjectKind::Custom("View".to_string())),
                (
                    "employee__search",
                    ObjectKind::Custom("Procedure".to_string()),
                ),
                (
                    "employee_search",
                    ObjectKind::Custom("PerlSymbol".to_string()),
                ),
            ],
        ] {
            let g = make_graph(&group);
            assert!(
                DefaultResolver::new().resolve(&g).conflicts.is_empty(),
                "{group:?}"
            );
        }
    }

    /// JavaScript beside Perl (LedgerSMB's `initialize` with `UI/` observed), and a third language.
    #[test]
    fn code_in_different_languages_sharing_a_name_does_not_conflict() {
        let g = make_graph(&[
            ("initialize", ObjectKind::Custom("JsSymbol".to_string())),
            ("initialize", ObjectKind::Custom("PerlSymbol".to_string())),
            ("initialize", ObjectKind::Custom("PythonSymbol".to_string())),
        ]);
        assert!(DefaultResolver::new().resolve(&g).conflicts.is_empty());
        // A JS module beside a same-named JS symbol is a JS-side question, Perl or not.
        let g = make_graph(&[
            ("store", ObjectKind::Custom("JsModule".to_string())),
            ("store", ObjectKind::Custom("JsSymbol".to_string())),
            ("store", ObjectKind::Custom("PerlSymbol".to_string())),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
    }

    /// The narrowing never hides what the database side would flag on its own, nor a third kind.
    #[test]
    fn perl_does_not_excuse_a_database_side_conflict_or_another_kind() {
        for group in [
            vec![
                ("orders", ObjectKind::Table),
                ("orders", ObjectKind::Custom("View".to_string())),
                ("orders", ObjectKind::Custom("PerlSymbol".to_string())),
            ],
            vec![
                ("orders", ObjectKind::Table),
                ("orders", ObjectKind::Custom("PerlSymbol".to_string())),
                ("orders", ObjectKind::Custom("Technology".to_string())),
            ],
        ] {
            let g = make_graph(&group);
            assert_eq!(
                DefaultResolver::new().resolve(&g).conflicts.len(),
                1,
                "{group:?}"
            );
        }
    }

    #[test]
    fn a_third_kind_mixed_into_the_perl_group_still_conflicts() {
        // The exclusion is exactly `{PerlPackage, PerlSymbol}` — any other kind sharing the name
        // stays a genuine, worth-flagging surprise.
        let g = make_graph(&[
            ("Template", ObjectKind::Custom("PerlPackage".to_string())),
            ("template", ObjectKind::Custom("PerlSymbol".to_string())),
            ("template", ObjectKind::Custom("Technology".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
    }

    /// Regression test for a real false-positive conflict found live on a two-binary workspace
    /// (`pdfbox.jar` + `mscorlib.dll`, RFC 0148): **258 conflicts, every one of them a
    /// `BinaryMethod` beside a same-named `BinaryField`**, which made `ekos resolve` refuse to
    /// proceed. Compilers guarantee this collision — a C# property is a backing field plus
    /// `get_`/`set_` methods, and `.ctor` normalizes to `ctor` for every type at once.
    #[test]
    fn a_binary_method_and_a_same_named_field_do_not_conflict() {
        let g = make_graph(&[
            ("Total", ObjectKind::Custom("BinaryMethod".to_string())),
            ("total", ObjectKind::Custom("BinaryField".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.conflicts.is_empty(),
            "a compiled method beside a same-named field is expected, not a conflict — got: {:?}",
            result.conflicts
        );
    }

    /// A field named after its own type (`private Interop interop;`) is the second real shape
    /// this fires on — the two conflicts left over after the method/field pair was excluded.
    #[test]
    fn a_binary_field_named_after_its_type_does_not_conflict() {
        let g = make_graph(&[
            ("Interop", ObjectKind::Custom("BinaryType".to_string())),
            ("interop", ObjectKind::Custom("BinaryField".to_string())),
        ]);
        assert!(DefaultResolver::new().resolve(&g).conflicts.is_empty());
    }

    #[test]
    fn a_non_declaration_kind_mixed_into_the_binary_group_still_conflicts() {
        // The exclusion covers only declarations inside one compiled type system. An assembly —
        // or anything else — sharing the name stays a genuine surprise worth flagging.
        for intruder in [
            ObjectKind::Custom("BinaryAssembly".to_string()),
            ObjectKind::Custom("ExternalIoBoundary".to_string()),
            ObjectKind::Custom("PythonModule".to_string()),
        ] {
            let g = make_graph(&[
                ("Total", ObjectKind::Custom("BinaryMethod".to_string())),
                ("total", ObjectKind::Custom("BinaryField".to_string())),
                ("total", intruder.clone()),
            ]);
            assert_eq!(
                DefaultResolver::new().resolve(&g).conflicts.len(),
                1,
                "{intruder} must still conflict"
            );
        }
    }

    #[test]
    fn a_binary_method_paired_with_an_unrelated_kind_still_conflicts() {
        // The exclusion requires *both* binary kinds. A `BinaryMethod` beside a `Table` is a real
        // cross-system name collision and must stay visible.
        let g = make_graph(&[
            ("Total", ObjectKind::Custom("BinaryMethod".to_string())),
            ("total", ObjectKind::Table),
        ]);
        assert_eq!(DefaultResolver::new().resolve(&g).conflicts.len(), 1);
    }

    #[test]
    fn two_perl_packages_sharing_a_name_are_not_silently_excluded() {
        // The exclusion requires *both* kinds to be present. A same-kind group never reaches it
        // (no kind mismatch), but pairing a PerlPackage with an unrelated kind must still fire.
        // (A `Table` was the unrelated kind here until RFC 0147 amendment (b) made code beside a
        // same-named database object expected; a declared `Technology` is still unrelated.)
        let g = make_graph(&[
            ("Template", ObjectKind::Custom("PerlPackage".to_string())),
            ("template", ObjectKind::Custom("Technology".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
    }

    #[test]
    fn a_relative_specifier_jsmodule_sharing_a_technology_name_still_conflicts() {
        // A local/relative import (`./utils`) is a real, structurally different thing from an
        // external npm package — the exclusion must not silently hide this collision, however
        // unlikely it is in practice for a local file to share a declared dependency's name.
        let g = make_graph(&[
            ("./utils", ObjectKind::Custom("Technology".to_string())),
            ("./utils", ObjectKind::Custom("JsModule".to_string())),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.conflicts.len(), 1);
    }

    /// Real bug, found 2026-08-03 rescanning a mixed-format real-content workspace with RFC
    /// 0025/0026's new mechanics: every file under this test's fixture directory shared the
    /// literal `docs/` path prefix, and `normalize()` never strips path segments — so the
    /// blocking key's "first 3 normalized chars" rule put every `Document` object in this
    /// workspace into one block regardless of the files' actual names, and `structural_score`'s
    /// same-kind 1.0 fallback (Documents have no `columns` property) supplied the same free +0.3
    /// floor devlog_27 already diagnosed for Section — except this hits genuinely unrelated
    /// documents (a PDF, a Markdown file, an HTML file, a plain-text file, an email), not
    /// near-duplicate pages of one book. Live repro: 7 entirely different files collapsed into one
    /// canonical `Document` object at confidence 0.90.
    ///
    /// **Fixed by RFC 0060** (raising `DEFAULT_MERGE_THRESHOLD` from 0.85 to 0.90) — found while
    /// fixing a separate, worse real over-merge (`analytics/`'s Person/Table/Document proposals,
    /// devlog_60): re-running this test with the new threshold now passes without any change to
    /// its own logic. Not a coincidence — this test's 7 documents merged at confidence 0.90 under
    /// the *old* 0.85 threshold precisely because they cleared it; the new threshold sits exactly
    /// at that boundary. The "block on basename" and "no free floor for kinds without columns"
    /// alternatives named below were not needed to close this specific case, though either remains
    /// available if a future real file pushes a similarly-shaped merge just over 0.90 again.
    ///
    /// Also now covered by the blanket `Custom("Document")` kind exclusion added 2026-08-25 (the
    /// real `pdf-reader` README over-merge) — kept as its own test regardless, since it exercises
    /// the threshold fix on its own real-repro shape, not just the newer, stronger guarantee.
    #[test]
    fn unrelated_documents_sharing_a_folder_prefix_do_not_all_merge() {
        let g = make_graph(&[
            (
                "docs/120 Data Science Interview Questions.pdf",
                ObjectKind::Custom("Document".into()),
            ),
            (
                "docs/41 Essential Machine Learning Interview Questions.pdf",
                ObjectKind::Custom("Document".into()),
            ),
            ("docs/rfc-0026.md", ObjectKind::Custom("Document".into())),
            ("docs/devlog-27.md", ObjectKind::Custom("Document".into())),
            ("docs/license.txt", ObjectKind::Custom("Document".into())),
            (
                "docs/identity-crate-docs.html",
                ObjectKind::Custom("Document".into()),
            ),
            (
                "docs/rollout-note.eml",
                ObjectKind::Custom("Document".into()),
            ),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "seven unrelated documents (different formats, different real content) must not be \
             proposed as one merge group just because they share a `docs/` folder prefix — got: {:?}",
            result.proposals
        );
    }

    /// Same root cause as the test above, one kind over: PDF/DOCX-derived
    /// `Table` objects (`crates/recovery/src/local_docs_analyzer.rs`, named
    /// `"{path}: table {n}"`) share both a long literal path prefix *and*
    /// previously had no comparable structural signal (`column_names` only
    /// applies to SQL-derived tables), so they got the exact same free
    /// structural-score floor. Live repro: 9 distinct tables from one real
    /// PDF — different content, different rows — collapsed into a single
    /// canonical `Table` object at confidence 0.99. Fixed by giving
    /// `structural_score` a second real signal, `similarity::row_cell_tokens`
    /// (Jaccard over each table's actual cell text, the same real content
    /// `local_docs_analyzer.rs` already stores under `properties["rows"]`) —
    /// this is the identical failure shape RFC 0024 already fixed for
    /// `Custom("Section")`, just on `ObjectKind::Table`, which RFC 0024
    /// deliberately left untouched (SQL-derived tables still need real
    /// fuzzy name dedup across files, so the fix couldn't be "exclude
    /// Table" — it had to distinguish PDF-sourced tables from SQL-sourced
    /// ones by an actual structural signal instead).
    #[test]
    fn distinct_pdf_tables_in_one_document_do_not_all_merge() {
        let mut g = KirGraph::new();
        let tables: &[(&str, &[&[&str]])] = &[
            (
                "docs/120 Data Science Interview Questions.pdf: table 1",
                &[
                    &["Question", "Topic"],
                    &["What is bias-variance tradeoff?", "ML theory"],
                ],
            ),
            (
                "docs/120 Data Science Interview Questions.pdf: table 2",
                &[&["Chapter", "Page"], &["Statistics", "12"]],
            ),
            (
                "docs/120 Data Science Interview Questions.pdf: table 3",
                &[
                    &["Term", "Definition"],
                    &["Overfitting", "Memorizing noise"],
                ],
            ),
            (
                "docs/120 Data Science Interview Questions.pdf: table 4",
                &[
                    &["Algorithm", "Use case"],
                    &["Random Forest", "Classification"],
                ],
            ),
        ];
        for (name, rows) in tables {
            let row_values: Vec<Vec<&str>> = rows.iter().map(|r| r.to_vec()).collect();
            let obj = KirObject::new(*name, ObjectKind::Table)
                .with_property("rows", serde_json::json!(row_values));
            g.add_object(obj);
        }
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "four distinct tables extracted from one PDF, with real distinct row content, must \
             not collapse into one canonical table just because they share a name prefix — got: \
             {:?}",
            result.proposals
        );
    }

    /// Two `Table` objects that share the same real row content (e.g. the same PDF re-extracted,
    /// or a genuinely duplicated table) must still be proposed for merge — the fix above must not
    /// make every PDF table look unique regardless of content.
    #[test]
    fn pdf_tables_with_identical_row_content_still_merge() {
        let rows =
            serde_json::json!([["Question", "Topic"], ["What is overfitting?", "ML theory"]]);
        let mut g = KirGraph::new();
        g.add_object(
            KirObject::new("docs/report-v1.pdf: table 1", ObjectKind::Table)
                .with_property("rows", rows.clone()),
        );
        g.add_object(
            KirObject::new("docs/report-v2.pdf: table 1", ObjectKind::Table)
                .with_property("rows", rows),
        );
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "two tables with identical real row content should still be proposed as one merge \
             group — got: {:?}",
            result.proposals
        );
    }

    #[test]
    fn three_way_transitivity_single_proposal() {
        let g = make_graph(&[
            ("customer", ObjectKind::Table),
            ("customers", ObjectKind::Table),
            ("customer_table", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "all three should merge into one group"
        );
        assert_eq!(result.proposals[0].source_ids.len(), 3);
    }

    #[test]
    fn stats_counts_pairs_and_candidates() {
        let g = make_graph(&[
            ("orders", ObjectKind::Table),
            ("order", ObjectKind::Table),
            ("products", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(result.stats.candidates_evaluated, 3);
        assert!(result.stats.pairs_compared >= 1);
    }

    #[test]
    fn custom_threshold_prevents_merge() {
        let g = make_graph(&[("orders", ObjectKind::Table), ("order", ObjectKind::Table)]);
        let result = DefaultResolver::new().with_threshold(0.999).resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "threshold 0.999 should prevent merge"
        );
    }

    #[test]
    fn result_is_serializable() {
        let g = make_graph(&[
            ("Customer", ObjectKind::Table),
            ("customer", ObjectKind::Table),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        let json = serde_json::to_string(&result).unwrap();
        let back: ResolutionResult = serde_json::from_str(&json).unwrap();
        assert_eq!(back.proposals.len(), result.proposals.len());
    }

    /// Regression test for the real-library finding (RFC 0024, devlog 27):
    /// pages of the same document share a long name prefix ("{path}: page
    /// ") that scores high on Jaro-Winkler even with `structural_score`'s
    /// same-kind 1.0 fallback removed from the picture — `Custom("Section")`
    /// objects must never be merge candidates regardless, since each is
    /// already deterministically identified by (document, page).
    #[test]
    fn section_objects_are_never_merged_even_with_near_identical_names() {
        let section = ObjectKind::Custom("Section".to_string());
        let g = make_graph(&[
            ("Cloud Design Patterns.pdf: page 1", section.clone()),
            ("Cloud Design Patterns.pdf: page 2", section.clone()),
            ("Cloud Design Patterns.pdf: page 213", section),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "Section objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Regression test for a real bug found live while smoke-testing Phase 6's
    /// demo (RFC 0027/0028): `Custom("TransformNode")` objects are named
    /// "{source_path}:{index}" (`lower_to_kir`), so every node parsed from one
    /// file shares a long name prefix — the identical failure shape as
    /// `Custom("Section")`. Before the fix, a real 3-node Source→Filter→Sink
    /// pipeline collapsed into one canonical object at confidence 0.99.
    #[test]
    fn transform_node_objects_are_never_merged_even_with_shared_source_prefix() {
        let transform_node = ObjectKind::Custom("TransformNode".to_string());
        let g = make_graph(&[
            ("new_load_customers.sql#0:0", transform_node.clone()),
            ("new_load_customers.sql#0:1", transform_node.clone()),
            ("new_load_customers.sql#0:2", transform_node),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "TransformNode objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Regression test for a real bug found live while real-data-testing RFC 0041 against this
    /// repo's own ~50-crate workspace: `Custom("RustSymbol")` objects sharing a common name
    /// suffix (this repo genuinely has `ConfluenceAnalyzerPass`, `PentahoAnalyzerPass`, and
    /// `GitAnalyzerPass`, each defined in a different file) scored above the merge threshold on
    /// name similarity alone (`structural_score`'s same-kind 1.0 fallback, no `columns` property
    /// to differentiate on) — the identical failure shape as `Section`/`TransformNode`. Before the
    /// fix, distinct structs from different files silently collapsed into one canonical object.
    #[test]
    fn rust_symbol_objects_are_never_merged_even_with_shared_name_suffix() {
        let rust_symbol = ObjectKind::Custom("RustSymbol".to_string());
        let g = make_graph(&[
            ("ConfluenceAnalyzerPass", rust_symbol.clone()),
            ("PentahoAnalyzerPass", rust_symbol.clone()),
            ("GitAnalyzerPass", rust_symbol),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "RustSymbol objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Regression test for a real bug found live while regenerating EKOS's own curated docs
    /// (RFC 0042): `Custom("Crate")` objects sharing the workspace's common `ekos-` name prefix
    /// scored above the merge threshold on name similarity alone (`structural_score`'s same-kind
    /// 1.0 fallback, no `columns` property to differentiate on) — the identical failure shape as
    /// `Section`/`TransformNode`/`RustSymbol`. Before the fix, 39 real crates collapsed into 1
    /// canonical object, silently dropping the entire crate/workspace dependency topology.
    #[test]
    fn crate_objects_are_never_merged_even_with_shared_name_prefix() {
        let crate_kind = ObjectKind::Custom("Crate".to_string());
        let g = make_graph(&[
            ("ekos-cli", crate_kind.clone()),
            ("ekos-common", crate_kind.clone()),
            ("ekos-compiler-core", crate_kind),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "Crate objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Regression test for a real bug found live while reading a real generated entity page for
    /// the analytics project (RFC 0081/RFC 0086's own docs quality effort): `Custom("ElixirModule")`
    /// was missing from the same blanket kind-exclusion list `RustSymbol`/`Crate` already needed —
    /// `Plausible.Auth.Password` (a real password-hashing module) scored a `SameAs` merge candidate
    /// against `PlausibleWeb.Plugins.API.Schemas.Funnel.CreateRequest` (a completely unrelated real
    /// module) at confidence 1.00, purely from `structural_score`'s same-kind fallback. Two module
    /// names sharing no real relationship must never merge just because both are `ElixirModule`.
    #[test]
    fn elixir_module_objects_are_never_merged_even_with_unrelated_names() {
        let elixir_module = ObjectKind::Custom("ElixirModule".to_string());
        let g = make_graph(&[
            ("Plausible.Auth.Password", elixir_module.clone()),
            (
                "PlausibleWeb.Plugins.API.Schemas.Funnel.CreateRequest",
                elixir_module,
            ),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "ElixirModule objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Same failure shape, `Custom("ElixirSymbol")`/`Custom("JsModule")`/`Custom("JsSymbol")` (RFC
    /// 0081/RFC 0085) — added to the same exclusion list in the same fix, verified here together
    /// since none had a real observed over-merge yet (matching how `Claim`/`ArchitectureGap` were
    /// added proactively rather than waiting for a seventh real incident).
    #[test]
    fn elixir_symbol_and_js_module_and_js_symbol_objects_are_never_merged() {
        for kind_name in ["ElixirSymbol", "JsModule", "JsSymbol"] {
            let kind = ObjectKind::Custom(kind_name.to_string());
            let g = make_graph(&[("handle_event", kind.clone()), ("handle_event_2", kind)]);
            let result = DefaultResolver::new().resolve(&g);
            assert!(
                result.proposals.is_empty(),
                "{kind_name} objects must never be merge candidates, got {:?}",
                result.proposals
            );
        }
    }

    #[test]
    fn claim_objects_are_never_merged_even_with_shared_statement_prefix() {
        // RFC 0065 Phase 1: claims derived from the same source crate share a long
        // "{crate} depends_on ..." prefix — the same failure shape as Crate's shared `ekos-*`
        // prefix — added to the exclusion list proactively, before any real over-merge occurred.
        let claim_kind = ObjectKind::Custom("Claim".to_string());
        let g = make_graph(&[
            ("ekos-cli depends_on ekos-common", claim_kind.clone()),
            ("ekos-cli depends_on ekos-kir", claim_kind.clone()),
            ("ekos-cli depends_on serde", claim_kind),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "Claim objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    #[test]
    fn architecture_gap_objects_are_never_merged_even_with_shared_question_prefix() {
        let gap_kind = ObjectKind::Custom("ArchitectureGap".to_string());
        let g = make_graph(&[
            ("unresolved dependency foo for ekos-cli", gap_kind.clone()),
            ("unresolved dependency bar for ekos-cli", gap_kind.clone()),
            ("unresolved dependency foo for ekos-kir", gap_kind),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "ArchitectureGap objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// Regression test for a real bug found live regenerating `pdf-reader`'s whole-project docs
    /// (2026-08-25): two real, distinct files (the project root's own `README.md`, and
    /// `frontend`'s unmodified Vite scaffold `README.md`) both compile to a `Custom("Document")`
    /// object literally named `"README.md"` — an exact name match, not just a shared prefix, so
    /// `structural_score`'s same-kind 1.0 fallback (no `columns` property) auto-merged them at
    /// confidence 1.00, silently dropping one of two genuinely distinct real files from the
    /// resolved ledger. The ninth occurrence of the identical failure shape as `Section`/
    /// `TransformNode`/`RustSymbol`/etc.
    #[test]
    fn document_objects_are_never_merged_even_with_identical_names() {
        let document = ObjectKind::Custom("Document".to_string());
        let g = make_graph(&[("README.md", document.clone()), ("README.md", document)]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result.proposals.is_empty(),
            "Document objects must never be merge candidates, got {:?}",
            result.proposals
        );
    }

    /// RFC 0026: the merge this feature exists to produce. The same real-world
    /// concept extracted from two different documents must resolve to one
    /// canonical object, even across case differences — otherwise cross-document
    /// concept linking never happens and the extraction pass is just per-document
    /// noise.
    #[test]
    fn concept_same_real_entity_across_two_documents_merges() {
        let concept = ObjectKind::Custom("Concept".to_string());
        let g = make_graph(&[
            ("Data Replication", concept.clone()),
            ("data replication", concept),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "the same concept named in two documents must merge, got {:?}",
            result.proposals
        );
        assert_eq!(result.proposals[0].source_ids.len(), 2);
    }

    /// RFC 0026, the opposite failure direction (devlog_27's shape applied to
    /// Concepts): a generic short name appears in unrelated documents meaning
    /// unrelated things, and must not collapse every mention into one object.
    /// Phrased as "not all merge" rather than "never merge" — some Concept
    /// merging is the correct outcome, as the test above asserts.
    #[test]
    fn concept_generic_short_names_across_unrelated_documents_do_not_all_merge() {
        let concept = ObjectKind::Custom("Concept".to_string());
        let g = make_graph(&[
            ("the API", concept.clone()),
            ("the API", concept.clone()),
            ("data", concept.clone()),
            ("data", concept),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert!(
            result
                .proposals
                .iter()
                .all(|p| p.source_ids.len() < g.objects.len()),
            "generic short Concept names must not all collapse into one group, got {:?}",
            result.proposals
        );
        assert!(
            result.proposals.is_empty(),
            "degenerate Concept names are excluded from blocking entirely, got {:?}",
            result.proposals
        );
    }

    /// A non-structurally-keyed `Custom` kind is unaffected by the exclusion — this pins the fix
    /// to `custom_kinds::is_structurally_keyed`, not `Custom` in general. `Issue` is
    /// `structurally_keyed: false` (RFC 0020 — identical titles legitimately merge).
    #[test]
    fn a_non_keyed_custom_kind_still_resolves_normally() {
        assert!(!ekos_kir::custom_kinds::is_structurally_keyed("Issue"));
        let issue = ObjectKind::Custom("Issue".to_string());
        let g = make_graph(&[
            ("acme/api#1: fix the flaky test", issue.clone()),
            ("acme/api#7: fix the flaky test", issue),
        ]);
        let result = DefaultResolver::new().resolve(&g);
        assert_eq!(
            result.proposals.len(),
            1,
            "two issues with the same normalized title should still merge"
        );
    }

    /// RFC 0135 Part D — every `ObjectKind::Custom("…")` string literal a `recover`/`compile`
    /// pass emits must have a `custom_kinds::REGISTRY` entry, so a new analyzer kind that skips it
    /// fails here rather than over-merging live weeks later (CLAUDE.md's recurring rediscovery).
    #[test]
    fn every_pipeline_custom_kind_is_registered() {
        use std::collections::BTreeSet;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let crates_dir = manifest.parent().expect("crates/identity has a parent");

        let mut emitted: BTreeSet<String> = BTreeSet::new();
        for sub in ["recovery/src", "semantic/src", "migrate/src"] {
            let root = crates_dir.join(sub);
            for entry in walkdir::WalkDir::new(&root)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
            {
                let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                // Skip `#[cfg(test)]` modules crudely: only scan up to the first `mod tests`.
                let src = text.split("mod tests").next().unwrap_or(&text);
                for cap in src.split("ObjectKind::Custom(").skip(1) {
                    if let Some(name) = cap
                        .trim_start()
                        .strip_prefix('"')
                        .and_then(|r| r.split('"').next())
                    {
                        emitted.insert(name.to_string());
                    }
                }
            }
        }
        assert!(
            !emitted.is_empty(),
            "found no ObjectKind::Custom producers — path wrong?"
        );

        let missing: Vec<&String> = emitted
            .iter()
            .filter(|n| ekos_kir::custom_kinds::lookup(n).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "these Custom object kinds are emitted by recover/compile but missing from \
             ekos_kir::custom_kinds::REGISTRY — add each with structurally_keyed set correctly: \
             {missing:?}"
        );
    }
}

#[cfg(test)]
mod rfc0224 {
    use super::*;

    /// Found on iDempiere: DDL tables named as parent and child, each stating only the same
    /// audit columns, were proposed as one thing (structural score 1.0).
    #[test]
    fn equal_columns_do_not_outweigh_a_different_word() {
        let mut g = KirGraph::new();
        for n in ["HR_ListType", "HR_ListLine"] {
            g.add_object(KirObject::new(n, ObjectKind::Table).with_property(
                "columns",
                serde_json::json!([{"name": "AD_Client_ID"}, {"name": "Created"}]),
            ));
        }
        assert!(DefaultResolver::new().resolve(&g).proposals.is_empty());
    }
}
