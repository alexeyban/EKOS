//! RFC 0298 §4.4 level 2: `ekos docs generate --layout data-project --narrate`.
//!
//! The model gets one block's fact bundle and nothing else; [`ekos_docs_gen::narrate::check`]
//! keeps the sentences its facts support and falls back to the template text otherwise. Answers
//! are cached under `<state>/docs/narration/` by the bundle's hash and the model, so a rerun over
//! unchanged facts makes no call. Opt-in: a model that is not local needs `--allow-metered`.

use anyhow::Result;
use ekos_compiler_core::EkosConfig;
use ekos_docs_gen::narrate::{self, Bundle};
use ekos_recovery::{LlmProvider, LlmRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a narration run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Narrated {
    /// Bundle key → the block to put on the page.
    pub blocks: BTreeMap<String, String>,
    pub called: usize,
    pub cached: usize,
    /// Blocks where no sentence survived the check.
    pub fell_back: usize,
    /// Sentences removed by the check.
    pub removed: usize,
}

/// Where narration answers are cached.
pub fn cache_dir(config: &EkosConfig, cwd: &Path) -> PathBuf {
    config.ekos_dir(cwd).join("docs").join("narration")
}

fn cache_file(dir: &Path, b: &Bundle, model: &str) -> PathBuf {
    let model: String = model
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    dir.join(format!("{}-{model}.json", b.hash()))
}

/// Narrate every bundle with `llm`: from the cache when the same facts were narrated by the same
/// model before, else by one call each. The calls run on a thread of their own with its own
/// runtime, so this can be called from synchronous code inside an async command.
pub fn narrate_all(
    llm: Arc<dyn LlmProvider>,
    bundles: &[Bundle],
    cache: &Path,
) -> Result<Narrated> {
    std::fs::create_dir_all(cache)?;
    let bundles = bundles.to_vec();
    let cache = cache.to_path_buf();
    std::thread::spawn(move || -> Result<Narrated> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async move {
            let mut out = Narrated::default();
            let model = llm.model_name().to_string();
            for b in &bundles {
                let file = cache_file(&cache, b, &model);
                let answer = match tokio::fs::read_to_string(&file)
                    .await
                    .ok()
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                    .and_then(|v| v["answer"].as_str().map(str::to_string))
                {
                    Some(a) => {
                        out.cached += 1;
                        a
                    }
                    None => {
                        let (system, user) = narrate::prompt(b);
                        let resp = llm
                            .complete(&LlmRequest {
                                system: &system,
                                user: &user,
                                prompt_version: narrate::PROMPT_VERSION,
                                max_tokens: 400,
                                history: &[],
                                cache_prefix: None,
                            })
                            .await
                            .map_err(|e| anyhow::anyhow!("narration of {}: {e}", b.key))?;
                        out.called += 1;
                        let v = serde_json::json!({"key": b.key, "model": model, "answer": resp.content});
                        tokio::fs::write(&file, format!("{v:#}\n")).await?;
                        resp.content
                    }
                };
                let verdict = narrate::check(&answer, b);
                out.removed += verdict.rejected.len();
                if !verdict.narrated {
                    out.fell_back += 1;
                }
                out.blocks
                    .insert(b.key.clone(), narrate::drafted_block(b, &verdict));
            }
            Ok(out)
        })
    })
    .join()
    .map_err(|_| anyhow::anyhow!("the narration thread panicked"))?
}

/// The guide pages with their narrated blocks in place.
pub fn apply(pages: &mut [ekos_docs_gen::estate::EstatePage], n: &Narrated) {
    for p in pages.iter_mut() {
        let prefix = format!("{}#", p.path);
        if n.blocks.keys().any(|k| k.starts_with(&prefix)) {
            p.body = narrate::replace_blocks(&p.body, &n.blocks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ekos_docs_gen::narrate::Fact;
    use ekos_recovery::{LlmError, LlmResponse};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Answers with three sentences: one cites nothing, one names a code no fact holds, one is
    /// right. Counts its calls.
    struct Scripted(AtomicUsize);

    #[async_trait::async_trait]
    impl LlmProvider for Scripted {
        fn model_name(&self) -> &str {
            "scripted"
        }
        async fn complete(&self, _req: &LlmRequest<'_>) -> Result<LlmResponse, LlmError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(LlmResponse {
                content:
                    "Orders are the heart of the business. A voided order has DOCSTATUS XX [F2]. \
                    Each row of C_ORDER is one order [F1]."
                        .into(),
                model: "scripted".into(),
                input_tokens: 0,
                output_tokens: 0,
                ..Default::default()
            })
        }
    }

    fn bundle() -> Bundle {
        Bundle {
            key: "guide/entities/c_order.md#what-it-is".into(),
            subject: "Order (C_ORDER)".into(),
            facts: vec![
                Fact {
                    id: "F1".into(),
                    source: "table:1".into(),
                    text: "Table C_ORDER is the Order table; one row is one order.".into(),
                },
                Fact {
                    id: "F2".into(),
                    source: "column:C_ORDER.DOCSTATUS".into(),
                    text: "DOCSTATUS: CO = Completed, VO = Voided.".into(),
                },
            ],
            fallback: "One row is one order.".into(),
        }
    }

    #[test]
    fn only_the_supported_sentence_survives_and_a_rerun_is_served_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let llm = Arc::new(Scripted(AtomicUsize::new(0)));
        let n = narrate_all(llm.clone(), &[bundle()], dir.path()).unwrap();
        assert_eq!((n.called, n.cached, n.removed, n.fell_back), (1, 0, 2, 0));
        let block = &n.blocks["guide/entities/c_order.md#what-it-is"];
        assert!(
            block.contains("Each row of C_ORDER is one order."),
            "{block}"
        );
        assert!(!block.contains("heart") && !block.contains("XX"), "{block}");
        assert!(block.contains("status=\"drafted\""));
        let again = narrate_all(llm.clone(), &[bundle()], dir.path()).unwrap();
        assert_eq!(
            (again.called, again.cached),
            (0, 1),
            "unchanged facts: no call"
        );
        assert_eq!(again.blocks, n.blocks);
        assert_eq!(llm.0.load(Ordering::SeqCst), 1);
        // Changed facts are a new bundle: asked again.
        let mut b = bundle();
        b.facts[1].text.push_str(" DR = Drafted.");
        let third = narrate_all(llm.clone(), &[b], dir.path()).unwrap();
        assert_eq!(third.called, 1);
    }

    #[test]
    fn a_page_gets_its_narrated_block_in_place() {
        let b = bundle();
        let mut pages = vec![ekos_docs_gen::estate::EstatePage {
            path: "guide/entities/c_order.md".into(),
            title: "Order".into(),
            body: format!("# Order\n\n{}\n", narrate::template_block(&b)),
        }];
        let v = narrate::check("Each row of C_ORDER is one order [F1].", &b);
        let n = Narrated {
            blocks: BTreeMap::from([(b.key.clone(), narrate::drafted_block(&b, &v))]),
            ..Default::default()
        };
        apply(&mut pages, &n);
        assert!(pages[0].body.contains("status=\"drafted\""));
        assert!(!pages[0].body.contains("status=\"template\""));
    }
}
