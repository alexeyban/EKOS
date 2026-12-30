//! RFC 0140 §1 — attach a real link back to source text for symbols that carry a span.
//!
//! RFC 0088 taught `rust_analyzer`, `elixir_analyzer` and `python_analyzer` to record a
//! `source_span` (`{start_line, end_line}`) per symbol. Nothing ever attached a *file* to it: those
//! analyzers emitted no `KirEvidence` at all (see `rust_analyzer.rs`'s own RFC 0079 note), so the
//! path survived only as an id-hash ingredient. A symbol therefore knew it lived at lines 200-322 —
//! of an unnamed file.
//!
//! Measured on the RFC 0138 suite before this existed: of 1,289 evidence claims rendered to the
//! model in a full run, **zero** carried a line number and only 26.4% carried any location. An
//! answer could cite a file and never a place in it, and no consumer could re-read the code behind
//! a claim.
//!
//! **Why persisting the fragment is safe.** The text comes from the analyzer's own `data.source`,
//! which reached it through the observation layer and has therefore already passed RFC 0043
//! redaction. That is the same reasoning that makes RFC 0140 §3 require query-time source reads to
//! come from the content-addressed artifact store rather than the live filesystem — reading a file
//! from disk later would be a new raw-content entry point that redaction never saw.

use ekos_kir::{KirEvidence, KirGraph, KirObject, SourceLocation};

/// Cap on a persisted fragment. The ledger does not hold a copy of the source: a longer symbol is
/// read by reference (RFC 0329), from its span and the hash of its whole text that [`attach`]
/// records, and `ekos_state` says that the fragment is a part.
const MAX_FRAGMENT_LINES: u64 = 40;

/// The `(start, end)` lines RFC 0088's `source_span` recorded for this object, if any.
pub(crate) fn span_lines(obj: &KirObject) -> Option<(u64, u64)> {
    let v = obj.properties.get("source_span")?;
    Some((v.get("start_line")?.as_u64()?, v.get("end_line")?.as_u64()?))
}

/// The source text of a 1-indexed, inclusive line range, capped at [`MAX_FRAGMENT_LINES`].
pub(crate) fn slice_lines(source: &str, start: u64, end: u64) -> String {
    let take = (end.saturating_sub(start) + 1).min(MAX_FRAGMENT_LINES) as usize;
    source
        .lines()
        .skip(start.saturating_sub(1) as usize)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Give `obj` a `KirEvidence` naming the file and line its span starts at, with the span's own
/// source as the fragment. No-op for an object without a `source_span` — analyzers that don't
/// compute one (SQL, git, docs) keep their existing file-level evidence.
pub(crate) fn attach(obj: &mut KirObject, source: &str, path: &str, graph: &mut KirGraph) {
    let Some((start, end)) = span_lines(obj) else {
        return;
    };
    let whole = ekos_common::source_ref::lines_of(source, start, end);
    obj.properties.insert(
        ekos_common::source_ref::SPAN_HASH.into(),
        ekos_common::source_ref::text_hash(&whole).into(),
    );
    let ev = KirEvidence::new(
        SourceLocation::at(path, start as u32),
        slice_lines(source, start, end),
    );
    obj.evidence.push(ev.id);
    graph.add_evidence(ev);
}

/// Give each object `is_target` selects that has no evidence of its own the evidence of the edges
/// pointing at it: up to `cap` ids, smallest first, so the choice does not depend on the order
/// files were read. For objects that exist only because something refers to them (an imported
/// module, a declared dependency): the reference is what proves them (issue #12 follow-up).
pub(crate) fn cite_incoming(
    graph: &mut KirGraph,
    is_target: impl Fn(&KirObject) -> bool,
    cap: usize,
) {
    let mut incoming: std::collections::HashMap<ekos_kir::KirId, Vec<ekos_kir::KirId>> =
        std::collections::HashMap::new();
    for r in &graph.relationships {
        incoming
            .entry(r.to)
            .or_default()
            .extend(r.evidence.iter().copied());
    }
    for o in graph
        .objects
        .iter_mut()
        .filter(|o| o.evidence.is_empty() && is_target(o))
    {
        if let Some(evs) = incoming.get(&o.id) {
            let mut evs = evs.clone();
            evs.sort_by_key(|id| id.0);
            evs.dedup();
            evs.truncate(cap);
            o.evidence = evs;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_kir::ObjectKind;

    fn symbol_with_span(start: u64, end: u64) -> KirObject {
        let mut o = KirObject::new("sym", ObjectKind::Custom("RustSymbol".into()));
        o.properties.insert(
            "source_span".into(),
            serde_json::json!({"start_line": start, "end_line": end}),
        );
        o
    }

    #[test]
    fn attaching_names_the_file_and_the_starting_line() {
        let mut g = KirGraph::default();
        let mut obj = symbol_with_span(3, 4);
        attach(&mut obj, "a\nb\nc\nd\ne\n", "src/demo.rs", &mut g);

        assert_eq!(obj.evidence.len(), 1, "the symbol must gain evidence");
        let ev = g.evidence.first().expect("evidence recorded on the graph");
        assert_eq!(ev.location.path, "src/demo.rs");
        assert_eq!(
            ev.location.line,
            Some(3),
            "a span without a file is unusable — the line must be paired with the path"
        );
        assert_eq!(
            ev.fragment, "c\nd",
            "the fragment is the span's real source"
        );
    }

    #[test]
    fn an_object_without_a_span_is_left_alone() {
        // SQL/git/docs analyzers record no span; they must not gain a fabricated location.
        let mut g = KirGraph::default();
        let mut obj = KirObject::new("t", ObjectKind::Table);
        attach(&mut obj, "irrelevant", "schema.sql", &mut g);
        assert!(obj.evidence.is_empty());
        assert!(g.evidence.is_empty());
    }

    /// Guard for the failure that made RFC 0140 §1 silently not ship.
    ///
    /// `PassManager::run_all` skips a pass when `manifest.version == pass.version()`, and
    /// `CompilerPass::version` has a trait default of `"v1"`. An analyzer that never overrides it
    /// is therefore **permanently cached**: changing its code cannot invalidate it, because
    /// `cache_inputs` only fingerprints the artifacts being read, not the logic reading them.
    ///
    /// On 2026-09-08 that cost a full 42-minute `recover`/`resolve`/`compile`/`commit`. Every
    /// stage exited 0 while `recover` reported `Passes run: 0, Passes skipped (cached): 9` and
    /// `Rust symbols recovered: 0` — the ledger was faithfully rebuilt from pre-change KIR, so
    /// nothing looked wrong until the output was actually inspected.
    ///
    /// This asserts only that the source-emitting analyzers have moved off the default. It cannot
    /// verify the version was bumped for the *right* reason — that stays a review matter — but it
    /// does catch the specific case of never having bumped at all.
    ///
    /// `javascript_analyzer` is included even though it emits no `source_span` (so it has no
    /// RFC 0140 §1 change): it writes the same `symbol_kind` property the other three do, and it
    /// was found sitting on the default `"v1"` during RFC 0141 §4 — the identical trap, one
    /// analyzer over.
    #[test]
    fn analyzers_emitting_source_evidence_declare_a_non_default_pass_version() {
        use ekos_compiler_core::pass::CompilerPass;

        let rust = crate::rust_analyzer::RustAnalyzerPass::new("w", vec![]);
        let python = crate::python_analyzer::PythonAnalyzerPass::new("w", vec![]);
        let elixir = crate::elixir_analyzer::ElixirAnalyzerPass::new("w", vec![]);
        let js = crate::javascript_analyzer::JavaScriptAnalyzerPass::new("w", vec![]);
        let java = crate::java_analyzer::JavaAnalyzerPass::new("w", vec![]);

        for pass in [
            &rust as &dyn CompilerPass,
            &python as &dyn CompilerPass,
            &elixir as &dyn CompilerPass,
            &js as &dyn CompilerPass,
            &java as &dyn CompilerPass,
        ] {
            assert_ne!(
                pass.version(),
                "v1",
                "{} still returns the default pass version, so the pass cache can never be \
                 invalidated by a change to its logic — bump `version()` when you change what \
                 the analyzer emits",
                pass.name(),
            );
        }
    }

    #[test]
    fn a_long_symbol_keeps_a_part_and_the_hash_of_the_whole() {
        let src: String = (1..=500).map(|i| format!("line{i}\n")).collect();
        let mut g = KirGraph::default();
        let mut obj = symbol_with_span(10, 400);
        attach(&mut obj, &src, "a.rs", &mut g);
        let whole = ekos_common::source_ref::lines_of(&src, 10, 400);
        assert_eq!(whole.lines().count(), 391);
        assert_eq!(
            obj.properties["source_sha256"],
            ekos_common::source_ref::text_hash(&whole)
        );
    }

    #[test]
    fn an_enormous_span_is_capped_but_still_starts_at_the_span() {
        let src: String = (1..=500).map(|i| format!("line{i}\n")).collect();
        let frag = slice_lines(&src, 10, 400);
        assert!(frag.starts_with("line10"));
        assert_eq!(frag.lines().count(), MAX_FRAGMENT_LINES as usize);
    }
}
