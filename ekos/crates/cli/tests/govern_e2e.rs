//! RFC 0315 P6.4 end to end, through the real `ekos` binary, on `tests/fixtures/ossie-tpcds`:
//!
//! - `ekos govern search` finds the fixture's tables, view and columns under their qualified names;
//! - `ekos govern asset` gives a table's page: a column's own comment, foreign keys, the view that reads it,
//!   and the facets not built yet named in `not_yet`;
//! - a second read comes from `<state>/govern/assets.json` and gives the same answer, byte for byte;
//! - a table removed from the scripts leaves the catalog after the next compile, though the append-only ledger
//!   keeps its object.

mod common;

use common::ok;
use serde_json::Value;
use std::path::Path;

fn json(ws: &Path, args: &[&str]) -> Value {
    let out = ok(ws, args);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}\n{out}"))
}

#[test]
fn the_catalog_lists_assets_with_pages_and_follows_the_current_compile() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    let ddl = ws.join("db").join("tpcds.sql");
    let original = std::fs::read_to_string(&ddl).unwrap();
    std::fs::write(
        &ddl,
        format!("{original}\n\nCREATE TABLE scratch_notes (id integer, note text);\n"),
    )
    .unwrap();
    common::pipeline(&ws);

    let tables = json(
        &ws,
        &[
            "govern", "search", "--type", "table", "--limit", "50", "--json",
        ],
    );
    let names: Vec<&str> = tables["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["qualified_name"].as_str().unwrap())
        .collect();
    for t in [
        "customer",
        "date_dim",
        "item",
        "store",
        "store_sales",
        "scratch_notes",
    ] {
        assert!(
            names.contains(&format!("script/postgres/{t}").as_str()),
            "{t} in {names:?}"
        );
    }
    assert_eq!(tables["current_compile"], true);
    let view = json(
        &ws,
        &[
            "govern",
            "search",
            "preferred_customers",
            "--type",
            "view",
            "--json",
        ],
    );
    assert_eq!(
        view["items"][0]["qualified_name"],
        "script/postgres/preferred_customers"
    );
    let col = json(
        &ws,
        &[
            "govern",
            "search",
            "c_preferred_cust_flag",
            "--type",
            "column",
            "--json",
        ],
    );
    assert_eq!(
        col["items"][0]["qualified_name"],
        "script/postgres/customer.c_preferred_cust_flag"
    );

    let page = json(
        &ws,
        &["govern", "asset", "script/postgres/customer", "--json"],
    );
    assert_eq!(
        page["asset"]["id"],
        tables["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "customer")
            .unwrap()["id"]
    );
    let flag = page["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "c_preferred_cust_flag")
        .unwrap();
    assert_eq!(
        flag["description"],
        "Y = preferred customer, N = not preferred"
    );
    let refs: Vec<&str> = page["lineage"]["references"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert!(
        refs.contains(&"script/postgres/store_sales"),
        "store_sales references customer: {refs:?}"
    );
    let down: Vec<&str> = page["lineage"]["downstream"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert!(
        down.contains(&"script/postgres/preferred_customers"),
        "the view reads customer: {down:?}"
    );
    assert!(
        page["not_yet"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().starts_with("policies"))
    );

    // The column page, by id.
    let col_id = col["items"][0]["id"].as_str().unwrap().to_string();
    let col_page = json(&ws, &["govern", "asset", &col_id, "--json"]);
    assert_eq!(
        col_page["description"][0]["text"],
        "Y = preferred customer, N = not preferred"
    );

    // A second read is served from the cache, with the same answer.
    let cache = ws.join(".ekos").join("govern").join("assets.json");
    assert!(cache.is_file(), "the index is cached");
    assert_eq!(
        ok(
            &ws,
            &["govern", "asset", "script/postgres/customer", "--json"]
        ),
        serde_json::to_string_pretty(&page).unwrap() + "\n"
    );

    // Removed from the scripts: gone from the catalog after the next compile; the ledger keeps the object.
    std::fs::write(&ddl, &original).unwrap();
    common::pipeline(&ws);
    let after = json(&ws, &["govern", "search", "scratch_notes", "--json"]);
    assert_eq!(after["total"], 0, "{after}");
    let history = ok(&ws, &["ekl", "FIND Object WHERE name = 'scratch_notes'"]);
    assert!(
        history.contains("scratch_notes"),
        "the ledger still has it: {history}"
    );
}

#[test]
fn a_domain_is_created_by_an_admin_and_confirmed_by_its_owner() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);

    let suggested = json(&ws, &["govern", "domain", "suggest", "--json"]);
    assert!(
        suggested["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["method"] == "name_prefix"),
        "{suggested}"
    );

    ok(
        &ws,
        &[
            "govern",
            "domain",
            "add",
            "Sales",
            "--owner",
            "ann",
            "--steward",
            "sam",
            "--rule",
            "name:store*",
            "--as",
            "admin",
        ],
    );
    let list = json(&ws, &["govern", "domain", "list", "--json"]);
    let sales = &list["domains"][0];
    assert_eq!(
        (
            sales["name"].as_str(),
            sales["state"].as_str(),
            sales["assets"].as_u64()
        ),
        (Some("Sales"), Some("proposed"), Some(2)),
        "store and store_sales: {list}"
    );
    assert_eq!(sales["changed_by"], "admin");

    let page = json(
        &ws,
        &["govern", "asset", "script/postgres/store_sales", "--json"],
    );
    assert_eq!(page["domain"]["name"], "Sales");
    assert_eq!(page["domain"]["state"], "proposed");
    assert_eq!(page["domain"]["rule"], "name:store*");
    assert!(
        !page["not_yet"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().starts_with("owner")),
        "the domain facet is built"
    );

    // Only an owner confirms.
    let refused = common::run(
        &ws,
        &["govern", "domain", "confirm", "Sales", "--as", "sam"],
    );
    assert!(!refused.status.success(), "a steward is not an owner");
    ok(
        &ws,
        &["govern", "domain", "confirm", "Sales", "--as", "ann"],
    );
    assert_eq!(
        json(&ws, &["govern", "asset", "script/postgres/store", "--json"])["domain"]["state"],
        "confirmed"
    );

    // A new rule needs a new confirmation.
    ok(
        &ws,
        &[
            "govern",
            "domain",
            "add",
            "Sales",
            "--rule",
            "name:item",
            "--as",
            "admin",
        ],
    );
    let list = json(&ws, &["govern", "domain", "list", "--json"]);
    assert_eq!(
        (
            list["domains"][0]["state"].as_str(),
            list["domains"][0]["assets"].as_u64()
        ),
        (Some("stale"), Some(3))
    );

    // What no domain takes.
    let un = json(
        &ws,
        &[
            "govern",
            "search",
            "--type",
            "table",
            "--domain",
            "unassigned",
            "--json",
        ],
    );
    let names: Vec<&str> = un["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["customer", "date_dim"], "{un}");
    assert_eq!(
        list["unassigned"].as_u64(),
        Some(2 + 1),
        "customer, date_dim and the view"
    );

    ok(
        &ws,
        &[
            "govern",
            "domain",
            "remove",
            "Sales",
            "--rule",
            "name:item",
            "--as",
            "admin",
        ],
    );
    assert_eq!(
        json(&ws, &["govern", "domain", "list", "--json"])["domains"][0]["state"],
        "confirmed",
        "the confirmed rules again"
    );
}

#[test]
fn a_glossary_term_is_drafted_from_a_business_meaning_and_approved_by_its_owner() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);

    let proposed = json(&ws, &["govern", "term", "propose", "--json"]);
    assert_eq!(proposed["semantics"], true);
    let p = proposed["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "PreferredCustomers")
        .expect("the view's filter is a business meaning");
    assert_eq!(
        p["links"][0]["asset"],
        "script/postgres/customer.c_preferred_cust_flag"
    );
    let concept = p["source"]
        .as_str()
        .unwrap()
        .trim_start_matches("concept:")
        .to_string();

    // No term without a domain.
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "term",
                "add",
                "Marketing/Preferred customer",
                "--as",
                "sam"
            ]
        )
        .status
        .success()
    );
    ok(
        &ws,
        &[
            "govern",
            "domain",
            "add",
            "Marketing",
            "--owner",
            "ann",
            "--rule",
            "name:customer",
            "--as",
            "admin",
        ],
    );
    ok(
        &ws,
        &[
            "govern",
            "term",
            "add",
            "Marketing/Preferred customer",
            "--from-concept",
            &concept,
            "--synonym",
            "VIP",
            "--as",
            "sam",
        ],
    );

    let page = json(
        &ws,
        &[
            "govern",
            "asset",
            "script/postgres/customer.c_preferred_cust_flag",
            "--json",
        ],
    );
    assert_eq!(page["terms"][0]["term"], "Marketing/Preferred customer");
    assert_eq!(page["terms"][0]["status"], "draft");
    // The meaning is no longer offered as new: its draft is named differently, but came from it.
    let again = json(&ws, &["govern", "term", "propose", "--json"]);
    let p = again["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "PreferredCustomers")
        .unwrap();
    assert_eq!(p["existing"], "Marketing/Preferred customer");
    assert_eq!(page["terms"][0]["how"], "concept");
    let table_page = json(
        &ws,
        &["govern", "asset", "script/postgres/customer", "--json"],
    );
    assert!(
        table_page["terms"].as_array().unwrap().is_empty(),
        "the link is to the column, not the table"
    );

    // Only the term's owner or a domain owner approves.
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "term",
                "approve",
                "Marketing/Preferred customer",
                "--as",
                "sam"
            ]
        )
        .status
        .success()
    );
    ok(
        &ws,
        &[
            "govern",
            "term",
            "approve",
            "Marketing/Preferred customer",
            "--as",
            "ann",
        ],
    );
    let shown = json(
        &ws,
        &[
            "govern",
            "term",
            "show",
            "Marketing/Preferred customer",
            "--json",
        ],
    );
    assert_eq!(shown["status"], "approved");
    assert_eq!(
        shown["definition"],
        "customer.c_preferred_cust_flag IN ('Y')"
    );
    let views: Vec<&str> = shown["impact"]["view"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        views,
        ["script/postgres/preferred_customers"],
        "the view that reads customer is affected"
    );

    // An edit is a new version; the approval no longer holds.
    ok(
        &ws,
        &[
            "govern",
            "term",
            "add",
            "Marketing/Preferred customer",
            "--definition",
            "A customer the CRM marks preferred (flag Y)",
            "--as",
            "sam",
        ],
    );
    let shown = json(
        &ws,
        &[
            "govern",
            "term",
            "show",
            "Marketing/Preferred customer",
            "--json",
        ],
    );
    assert_eq!(shown["status"], "changed");
    let history: Vec<&str> = shown["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        history,
        ["draft", "approved", "changed"],
        "every version is kept"
    );
    // What changed since the approval, read against the approved version; who may approve it again.
    assert_eq!(shown["since_approval"][0]["field"], "definition");
    assert_eq!(
        shown["since_approval"][0]["approved"],
        "customer.c_preferred_cust_flag IN ('Y')"
    );
    assert_eq!(shown["since_approval"].as_array().unwrap().len(), 1);
    assert!(
        shown["deciders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d == "ann")
    );

    ok(
        &ws,
        &[
            "govern",
            "term",
            "deprecate",
            "Marketing/Preferred customer",
            "--as",
            "ann",
        ],
    );
    let listed = json(
        &ws,
        &["govern", "term", "list", "--status", "deprecated", "--json"],
    );
    assert_eq!(listed["total"], 1);
}

#[test]
fn labels_are_applied_from_evidence_and_only_a_person_takes_one_off() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);

    let v = json(&ws, &["govern", "label", "list", "--json"]);
    assert_eq!(v["review_state"], true);
    let mut placed: Vec<(String, String, String)> = v["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["node"].as_str().unwrap().to_string(),
                p["label"].as_str().unwrap().to_string(),
                p["state"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    placed.sort();
    assert_eq!(
        placed,
        [
            (
                "script/postgres/customer.c_email_address".to_string(),
                "email".to_string(),
                "applied".to_string()
            ),
            (
                "script/postgres/customer.c_first_name".to_string(),
                "person_name".to_string(),
                "applied".to_string()
            ),
            (
                "script/postgres/customer.c_last_name".to_string(),
                "person_name".to_string(),
                "applied".to_string()
            ),
        ],
        "applied before anyone confirms; ss_net_profit is no national id"
    );

    let page = json(
        &ws,
        &[
            "govern",
            "asset",
            "script/postgres/customer.c_email_address",
            "--json",
        ],
    );
    assert_eq!(page["labels"][0]["label"], "email");
    assert_eq!(page["labels"][0]["level"], "confidential");
    let table = json(
        &ws,
        &["govern", "asset", "script/postgres/customer", "--json"],
    );
    assert_eq!(
        table["labels"].as_array().unwrap().len(),
        3,
        "a table lists its labelled columns"
    );

    ok(
        &ws,
        &[
            "govern",
            "label",
            "confirm",
            "script/postgres/customer.c_email_address",
            "email",
            "--as",
            "ann",
        ],
    );
    // A downgrade needs a reason, and the column must carry the label.
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "label",
                "downgrade",
                "script/postgres/customer.c_first_name",
                "person_name",
                "--as",
                "ann"
            ]
        )
        .status
        .success()
    );
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "label",
                "downgrade",
                "script/postgres/item.i_item_sk",
                "email",
                "--reason",
                "x",
                "--as",
                "ann"
            ]
        )
        .status
        .success()
    );
    ok(
        &ws,
        &[
            "govern",
            "label",
            "downgrade",
            "script/postgres/customer.c_first_name",
            "person_name",
            "--reason",
            "a loyalty tier name, not a person's",
            "--as",
            "ann",
        ],
    );

    let v = json(&ws, &["govern", "label", "list", "--json"]);
    let state = |node: &str| {
        v["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["node"] == node)
            .unwrap()["state"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        state("script/postgres/customer.c_email_address"),
        "confirmed"
    );
    assert_eq!(state("script/postgres/customer.c_first_name"), "downgraded");
    assert_eq!(state("script/postgres/customer.c_last_name"), "applied");
    assert!(
        v["exceptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["reason"].as_str().unwrap().contains("loyalty tier"))
    );
}

#[test]
fn quality_has_no_score_without_rules_and_the_page_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    // TPC-DS has no lakehouse: no test, no reconciliation, so no rule and no score — never a made-up 100%.
    let v = json(&ws, &["govern", "quality", "--json"]);
    assert_eq!(v["rules"], 0);
    assert_eq!(v["total"], 0, "only lakehouse tables are scored");
    let page = json(
        &ws,
        &["govern", "asset", "script/postgres/customer", "--json"],
    );
    assert!(page["quality"].is_null());
    assert_eq!(page["not_yet"], serde_json::json!(["policies (P6.17)"]));
}

/// What a gold mart leaves in the ledger (ekos-lakehouse writes these): the specification document, the mart, the
/// requirement approval bound to the specification's SHA-256, and the merge of the model built from it.
fn plant_mart(ws: &Path, merged_from: &str) {
    use ekos_kir::{KirObject, ObjectKind};
    let config = ekos_compiler_core::EkosConfig::from_file(&ws.join("ekos.toml")).unwrap();
    let store = ekos::commands::store::open_store(&config, ws).unwrap();
    let add = |name: &str, kind: &str, props: Value| {
        let mut o = KirObject::new(name, ObjectKind::Custom(kind.into()));
        if let Value::Object(m) = props {
            o.properties = m.into_iter().collect();
        }
        store.append_object(&o).unwrap();
    };
    add(
        "marts/store_sales_by_month.md",
        "Document",
        serde_json::json!({ "excerpt": "Store sales per month and store.", "front_matter": { "mart": "store_sales_by_month", "grain": ["month", "store"] } }),
    );
    add(
        "gold mart store_sales_by_month",
        "LakehouseMart",
        serde_json::json!({ "mart": "store_sales_by_month", "status": "proposed" }),
    );
    add(
        "mart requirement store_sales_by_month",
        "LakehouseApproval",
        serde_json::json!({ "subject": "mart requirement", "mart": "store_sales_by_month", "by": "ann", "at": "2026-12-22T09:00:00Z", "digest": "d1", "needs": ["store_sales"] }),
    );
    add(
        "gold mart store_sales_by_month merged",
        "LakehouseApproval",
        serde_json::json!({ "subject": "gold mart", "mart": "store_sales_by_month", "by": "bob", "at": "2026-12-22T09:30:00Z", "requirement_digest": merged_from }),
    );
}

#[test]
fn a_product_is_drafted_from_an_approved_spec_and_only_its_owner_publishes_it() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    plant_mart(&ws, "d1");

    let v = json(&ws, &["govern", "product", "list", "--json"]);
    assert_eq!(v["total"], 1);
    assert_eq!(v["products"][0]["status"], "proposal");
    assert_eq!(
        v["products"][0]["purpose"],
        "Store sales per month and store."
    );

    // A proposal is not published; a written draft without access is not either; nor by anyone but its owner.
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "product",
                "publish",
                "store_sales_by_month",
                "--as",
                "ann"
            ]
        )
        .status
        .success()
    );
    ok(
        &ws,
        &[
            "govern",
            "product",
            "add",
            "store_sales_by_month",
            "--owner",
            "ann",
            "--as",
            "ann",
        ],
    );
    let refused = common::run(
        &ws,
        &[
            "govern",
            "product",
            "publish",
            "store_sales_by_month",
            "--as",
            "ann",
        ],
    );
    assert!(String::from_utf8_lossy(&refused.stderr).contains("how to get access"));
    ok(
        &ws,
        &[
            "govern",
            "product",
            "add",
            "store_sales_by_month",
            "--access",
            "Ask ann for read access to gold.",
            "--as",
            "ann",
        ],
    );
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "product",
                "publish",
                "store_sales_by_month",
                "--as",
                "bob"
            ]
        )
        .status
        .success()
    );
    ok(
        &ws,
        &[
            "govern",
            "product",
            "publish",
            "store_sales_by_month",
            "--as",
            "ann",
        ],
    );

    let page = json(
        &ws,
        &[
            "govern",
            "product",
            "show",
            "store_sales_by_month",
            "--json",
        ],
    );
    assert_eq!(page["status"], "published");
    assert_eq!(page["product"]["spec"]["model_matches_spec"], true);
    assert!(
        page["service_levels"]["freshness_stated"].is_null(),
        "no schedule in the ledger, none invented"
    );
    assert_eq!(page["history"].as_array().unwrap().len(), 3);

    // An edit after publishing: changed, until the owner publishes again.
    ok(
        &ws,
        &[
            "govern",
            "product",
            "add",
            "store_sales_by_month",
            "--purpose",
            "Store sales per month, store and channel.",
            "--as",
            "bob",
        ],
    );
    assert_eq!(
        json(
            &ws,
            &[
                "govern",
                "product",
                "show",
                "store_sales_by_month",
                "--json"
            ]
        )["status"],
        "changed"
    );
}

#[test]
fn a_product_whose_model_was_merged_from_another_spec_cannot_be_published() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    plant_mart(&ws, "an-earlier-spec");
    ok(
        &ws,
        &[
            "govern",
            "product",
            "add",
            "store_sales_by_month",
            "--owner",
            "ann",
            "--access",
            "Ask ann.",
            "--as",
            "ann",
        ],
    );
    let refused = common::run(
        &ws,
        &[
            "govern",
            "product",
            "publish",
            "store_sales_by_month",
            "--as",
            "ann",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("built from the approved specification")
    );
}

#[test]
fn search_reads_descriptions_and_filters_by_label() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["qualified_name"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    // A view named `preferred_customers` leads (its name starts with the query); the column whose comment says
    // "preferred customer" is found too, through its text.
    let v = json(&ws, &["govern", "search", "preferred", "--json"]);
    assert_eq!(
        names(&v)[0],
        "script/postgres/preferred_customers",
        "{:?}",
        names(&v)
    );
    let col = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["qualified_name"] == "script/postgres/customer.c_preferred_cust_flag")
        .expect("the commented column");
    assert!(col["matched"]["text"].is_number());
    // A label filter: the labelled column and its table, nothing else.
    let v = json(&ws, &["govern", "search", "--label", "email", "--json"]);
    let mut got = names(&v);
    got.sort();
    assert_eq!(
        got,
        [
            "script/postgres/customer",
            "script/postgres/customer.c_email_address"
        ]
    );
    // The exact name leads.
    let v = json(
        &ws,
        &["govern", "search", "customer", "--type", "table", "--json"],
    );
    assert_eq!(names(&v)[0], "script/postgres/customer");
    // An unknown type is refused, not ignored.
    assert!(
        !common::run(&ws, &["govern", "search", "x", "--type", "tabel"])
            .status
            .success()
    );
}

#[test]
fn lineage_reads_the_compiled_edges_the_way_data_moves() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let g = json(
        &ws,
        &[
            "govern",
            "lineage",
            "script/postgres/customer",
            "--direction",
            "down",
            "--depth",
            "2",
            "--json",
        ],
    );
    assert_eq!(g["root"], "script/postgres/customer");
    assert_eq!(g["level"], "table");
    let edge = g["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["to"] == "script/postgres/preferred_customers")
        .expect("the view that reads customer is downstream");
    assert_eq!(edge["from"], "script/postgres/customer");
    assert_eq!(edge["origin"], "compiled");
    let node = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "script/postgres/preferred_customers")
        .unwrap();
    assert_eq!(node["step"], 1);
    assert!(
        g["not_yet"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("charts")),
        "what is not built is named"
    );
    // Upstream of the view, the same edge, the other way round.
    let up = json(
        &ws,
        &[
            "govern",
            "lineage",
            "script/postgres/preferred_customers",
            "--direction",
            "up",
            "--json",
        ],
    );
    assert!(
        up["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "script/postgres/customer" && n["step"] == -1)
    );
    // A bad argument is refused, not guessed.
    assert!(
        !common::run(
            &ws,
            &[
                "govern",
                "lineage",
                "script/postgres/customer",
                "--depth",
                "9",
                "--json"
            ]
        )
        .status
        .success()
    );
}

#[test]
fn estate_health_counts_are_their_lists_and_a_decision_clears_its_item() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);

    let domain = |v: &Value, name: &str| -> Value {
        v["domains"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["domain"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let count =
        |v: &Value, name: &str, list: &str| domain(v, name)["counts"][list].as_u64().unwrap_or(0);
    let v = json(&ws, &["govern", "health", "--json"]);
    // Scenario 3: the unowned count is what `domain list` calls unassigned, the label count what `label list` holds.
    let unassigned = json(&ws, &["govern", "domain", "list", "--json"])["unassigned"]
        .as_u64()
        .unwrap();
    assert_eq!(count(&v, "(unassigned)", "unowned"), unassigned);
    let applied = json(
        &ws,
        &[
            "govern", "label", "list", "--state", "applied", "--origin", "own", "--json",
        ],
    )["total"]
        .as_u64()
        .unwrap();
    assert_eq!(count(&v, "(unassigned)", "unconfirmed_labels"), applied);
    assert_eq!(applied, 3);
    for list in ["unowned", "undescribed", "unconfirmed_labels"] {
        let l = json(
            &ws,
            &[
                "govern", "health", "--list", list, "--limit", "100000", "--json",
            ],
        );
        assert_eq!(
            l["list"]["total"].as_u64().unwrap(),
            count(&v, "(unassigned)", list),
            "{list}"
        );
        assert!(
            l["list"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["action"]["kind"].is_string())
        );
    }
    assert!(
        !common::run(&ws, &["govern", "health", "--list", "secrets", "--json"])
            .status
            .success()
    );

    // A person's decisions take items off: a confirmed label, a domain with an owner, a term (drafts are counted).
    ok(
        &ws,
        &[
            "govern",
            "label",
            "confirm",
            "script/postgres/customer.c_email_address",
            "email",
            "--as",
            "ann",
        ],
    );
    ok(
        &ws,
        &[
            "govern",
            "domain",
            "add",
            "Sales",
            "--rule",
            "name:customer",
            "--owner",
            "ann",
            "--as",
            "sam",
        ],
    );
    ok(
        &ws,
        &[
            "govern",
            "term",
            "add",
            "Sales/Customer",
            "--definition",
            "a buyer",
            "--as",
            "sam",
        ],
    );
    let after = json(&ws, &["govern", "health", "--json"]);
    let labels_left: u64 = ["(unassigned)", "Sales"]
        .iter()
        .map(|d| count(&after, d, "unconfirmed_labels"))
        .sum();
    assert_eq!(labels_left, 2);
    let sales = domain(&after, "Sales");
    assert_eq!(sales["counts"]["unowned"], 0);
    assert!(sales["owned"].as_u64().unwrap() > 0);
    assert_eq!(sales["counts"]["draft_terms"], 1);
    assert!(sales["labels_confirmed"].as_u64().unwrap() >= 1);
    assert!(count(&after, "(unassigned)", "unowned") < unassigned);
}

#[test]
fn a_policy_is_written_by_the_owner_approved_by_another_and_a_request_is_decided_by_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let refused = |args: &[&str], why: &str| {
        let out = common::run(&ws, args);
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(
            !out.status.success() && err.contains(why),
            "{args:?}: expected `{why}`, got {err}"
        );
    };
    ok(
        &ws,
        &[
            "govern",
            "domain",
            "add",
            "Sales",
            "--rule",
            "name:customer",
            "--owner",
            "ann",
            "--as",
            "admin",
        ],
    );
    let table = "script/postgres/customer";
    let yaml = dir.path().join("policy.yaml");
    let write = |filter: &str| {
        std::fs::write(
            &yaml,
            format!(
                "policy: analysts-read-customers\non: {{ asset: {table} }}\ngrant: [read]\nto: {{ group: analysts }}\nrow_filter: \"{filter}\"\nmask:\n  email: hash\nmin_group_size: 10\nexpires: 2099-06-30\n"
            ),
        )
        .unwrap();
    };
    let file = yaml.to_str().unwrap().to_string();

    // Only the target's owner writes it; a filter reads the table's own columns, one expression, no subquery.
    write("c_customer_sk > 0");
    refused(
        &["govern", "policy", "add", "--file", &file, "--as", "sam"],
        "written by an owner",
    );
    write("nowhere = 1");
    refused(
        &["govern", "policy", "add", "--file", &file, "--as", "ann"],
        "nowhere is no column",
    );
    write("c_customer_sk IN (SELECT 1)");
    refused(
        &["govern", "policy", "add", "--file", &file, "--as", "ann"],
        "no subquery",
    );
    write("c_customer_sk > 0");
    ok(
        &ws,
        &["govern", "policy", "add", "--file", &file, "--as", "ann"],
    );
    let show = |name: &str| json(&ws, &["govern", "policy", "show", name, "--json"]);
    let p = show("analysts-read-customers");
    assert_eq!(p["status"], "draft");
    assert!(
        p["enforced_by"].as_array().is_some_and(|a| a.len() == 2),
        "{p}"
    );
    assert_eq!(p["policy"]["mask"]["email"], "hash");

    // A second person approves; an edit leaves it changed, and its writer may not approve it.
    refused(
        &[
            "govern",
            "policy",
            "approve",
            "analysts-read-customers",
            "--as",
            "ann",
        ],
        "second person",
    );
    ok(
        &ws,
        &[
            "govern",
            "policy",
            "approve",
            "analysts-read-customers",
            "--as",
            "lee",
        ],
    );
    assert_eq!(show("analysts-read-customers")["status"], "approved");
    ok(
        &ws,
        &[
            "govern",
            "policy",
            "add",
            "analysts-read-customers",
            "--min-group-size",
            "20",
            "--as",
            "ann",
        ],
    );
    assert_eq!(show("analysts-read-customers")["status"], "changed");
    refused(
        &[
            "govern",
            "policy",
            "approve",
            "analysts-read-customers",
            "--as",
            "ann",
        ],
        "second person",
    );
    ok(
        &ws,
        &[
            "govern",
            "policy",
            "approve",
            "analysts-read-customers",
            "--as",
            "lee",
        ],
    );

    // A request: decided by the owner, never by who raised it; approval writes a grant with two people on it.
    let on = format!("asset:{table}");
    ok(
        &ws,
        &[
            "govern",
            "request",
            "raise",
            "--on",
            &on,
            "--purpose",
            "churn study",
            "--days",
            "14",
            "--as",
            "sam",
        ],
    );
    ok(
        &ws,
        &[
            "govern",
            "request",
            "raise",
            "--on",
            &on,
            "--purpose",
            "just curious",
            "--days",
            "7",
            "--as",
            "kim",
        ],
    );
    let list = json(&ws, &["govern", "request", "list", "--json"]);
    let id_of = |who: &str| {
        list["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["requester"] == who)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (sam, kim) = (id_of("sam"), id_of("kim"));
    refused(
        &["govern", "request", "approve", &sam, "--as", "sam"],
        "never by who raised it",
    );
    refused(
        &["govern", "request", "approve", &sam, "--as", "lee"],
        "only ann may decide",
    );
    ok(&ws, &["govern", "request", "approve", &sam, "--as", "ann"]);
    refused(
        &["govern", "request", "refuse", &kim, "--as", "ann"],
        "needs --reason",
    );
    ok(
        &ws,
        &[
            "govern",
            "request",
            "refuse",
            &kim,
            "--reason",
            "no purpose",
            "--as",
            "ann",
        ],
    );
    let r = json(&ws, &["govern", "request", "show", &sam, "--json"]);
    assert_eq!(r["state"], "approved");
    let grant = r["policy"].as_str().unwrap().to_string();
    let g = show(&grant);
    assert_eq!(g["status"], "approved");
    assert_eq!(g["policy"]["author"], "sam");
    assert_eq!(g["policy"]["approval"]["by"], "ann");
    assert_eq!(g["policy"]["to"]["kind"], "person");

    // The owner withdraws a policy with the reason; the audit holds every step.
    refused(
        &[
            "govern",
            "policy",
            "withdraw",
            "analysts-read-customers",
            "--as",
            "ann",
        ],
        "needs --reason",
    );
    ok(
        &ws,
        &[
            "govern",
            "policy",
            "withdraw",
            "analysts-read-customers",
            "--reason",
            "replaced",
            "--as",
            "ann",
        ],
    );
    assert_eq!(show("analysts-read-customers")["status"], "withdrawn");
    let audit = json(&ws, &["govern", "audit", "--json"]);
    let steps: Vec<String> = audit["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            format!(
                "{} {} {}",
                e["subject"].as_str().unwrap().split(' ').next().unwrap(),
                e["what"].as_str().unwrap(),
                e["by"].as_str().unwrap()
            )
        })
        .collect();
    for expected in [
        "policy written ann",
        "policy approved lee",
        "policy edited ann",
        "policy withdrawn ann",
        "request raised sam",
        "request approved ann",
        "request refused ann",
    ] {
        assert!(
            steps.iter().any(|s| s == expected),
            "{expected} in {steps:?}"
        );
    }
}

#[test]
fn openlineage_events_become_runs_and_imported_lineage_without_values() {
    let dir = tempfile::tempdir().unwrap();
    let ws = common::tpcds_workspace(dir.path());
    common::pipeline(&ws);
    let event = |kind: &str, time: &str| {
        serde_json::json!({
            "eventType": kind, "eventTime": time,
            "producer": "https://github.com/OpenLineage/OpenLineage/tree/1.20.0/integration/airflow",
            "schemaURL": "https://openlineage.io/spec/2-0-2/OpenLineage.json#/$defs/RunEvent",
            "run": { "runId": "0193f1c2-aaaa-7bbb-8ccc-000000000002" },
            "job": { "namespace": "airflow", "name": "summaries", "facets": { "sql": { "query": "SELECT 'SECRET-ROW-42'" } } },
            "inputs": [{ "namespace": "postgres://db:5432", "name": "tpcds.public.customer",
                "inputFacets": { "dataQualityMetrics": { "rowCount": 100, "columnMetrics": { "c_email_address": { "nullCount": 2, "max": "SECRET-ROW-42" } } } } }],
            "outputs": [{ "namespace": "s3://AKIAIOSFODNN7EXAMPLE-bucket", "name": "marts.customer_summary",
                "facets": { "columnLineage": { "fields": { "email": { "inputFields": [
                    { "namespace": "postgres://db:5432", "name": "tpcds.public.customer", "field": "c_email_address" } ] } } } } }]
        })
    };
    let file = dir.path().join("events.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}\n{}\n",
            event("START", "2026-12-23T09:00:00Z"),
            event("COMPLETE", "2026-12-23T09:05:00Z")
        ),
    )
    .unwrap();
    let path = file.to_str().unwrap();

    let dry = json(&ws, &["import", "openlineage", path, "--dry-run", "--json"]);
    assert_eq!(dry["runs_written"], 0);
    assert_eq!(
        json(&ws, &["govern", "openlineage", "--json"])["total"],
        0,
        "a dry run writes nothing"
    );
    let first = json(&ws, &["import", "openlineage", path, "--json"]);
    assert_eq!(
        (first["events"].as_u64(), first["runs_written"].as_u64()),
        (Some(2), Some(1))
    );
    assert!(
        first["dropped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d == "job.sql")
    );
    let again = json(&ws, &["import", "openlineage", path, "--json"]);
    assert_eq!(
        (again["runs_written"].as_u64(), again["unchanged"].as_u64()),
        (Some(0), Some(1))
    );

    let runs = json(&ws, &["govern", "openlineage", "--json"]);
    let text = runs.to_string();
    assert!(
        !text.contains("SECRET-ROW-42"),
        "a value reached the ledger: {text}"
    );
    assert!(
        !text.contains("AKIAIOSFODNN7EXAMPLE"),
        "a secret was not redacted: {text}"
    );
    let run = &runs["runs"][0];
    assert_eq!(run["state"], "COMPLETE");
    assert_eq!(run["inputs"][0]["asset"], "script/postgres/customer");
    assert_eq!(run["outputs"][0]["external"], true);
    assert_eq!(runs["imported_edges"]["tables"], 1);

    let g = json(
        &ws,
        &[
            "govern",
            "lineage",
            "script/postgres/customer",
            "--direction",
            "down",
            "--depth",
            "1",
            "--json",
        ],
    );
    let imported: Vec<&Value> = g["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["origin"] == "imported")
        .collect();
    assert_eq!(imported.len(), 1, "{g}");
    assert!(
        imported[0]["to"]
            .as_str()
            .unwrap()
            .starts_with("openlineage/")
    );
    assert_eq!(imported[0]["via"], "openlineage");
    // Another tool's dataset is in the catalog as an external asset, but no estate list counts it.
    let health = json(
        &ws,
        &[
            "govern", "health", "--list", "unowned", "--limit", "10000", "--json",
        ],
    );
    assert!(
        !health["list"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["subject"].as_str().unwrap().starts_with("openlineage/"))
    );
}
