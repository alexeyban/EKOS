//! Catalog search (RFC 0315 §6): assets, terms and products ranked together; a name match first, then text; filters
//! applied before ranking; the same answer every time.

use ekos_govern::search::{Bm25, Entry, Facets, search, tokens};

fn entry(key: &str, name: &str, text: &str, kind: &str) -> Entry {
    Entry {
        key: key.into(),
        name: name.into(),
        text: format!("{key} {name} {text}"),
        facets: Facets {
            kind: kind.into(),
            ..Facets::default()
        },
    }
}

fn catalog() -> Vec<Entry> {
    vec![
        entry(
            "dolibarr_db/dolibarr.llx_societe",
            "llx_societe",
            "Third parties: customers and suppliers",
            "table",
        ),
        entry(
            "dolibarr_db/dolibarr.llx_societe.email",
            "email",
            "e-mail address of the third party email",
            "column",
        ),
        entry(
            "dolibarr_db/dolibarr.llx_facture",
            "llx_facture",
            "Customer invoices",
            "table",
        ),
        entry(
            "lakehouse/silver/dolibarr__llx_societe",
            "dolibarr__llx_societe",
            "",
            "table",
        ),
        entry(
            "sales/customer",
            "customer",
            "A third party that buys from us; synonyms client buyer",
            "term",
        ),
        entry(
            "receivables_by_customer",
            "receivables_by_customer",
            "What each customer still owes, tax included",
            "product",
        ),
    ]
}

fn keys(entries: &[Entry], query: &str, keep: &dyn Fn(usize) -> bool) -> Vec<String> {
    let bm25 = Bm25::new(entries);
    search(entries, &bm25, query, keep)
        .into_iter()
        .map(|h| entries[h.entry].key.clone())
        .collect()
}

#[test]
fn identifiers_are_split_into_words() {
    assert_eq!(
        tokens("dolibarr_db/dolibarr.llx_societe"),
        ["dolibarr", "db", "dolibarr", "llx", "societe"]
    );
    assert_eq!(tokens("CustomerEmail"), ["customeremail"]);
    // A plain plural meets its singular; `ss` and short words stay.
    assert_eq!(
        tokens("customers address bus"),
        ["customer", "address", "bus"]
    );
}

#[test]
fn the_exact_name_comes_first_then_what_the_text_says() {
    let e = catalog();
    let got = keys(&e, "llx_societe", &|_| true);
    assert_eq!(got[0], "dolibarr_db/dolibarr.llx_societe", "{got:?}");
    // Terms and products are found by what they say, beside the assets.
    let got = keys(&e, "customer", &|_| true);
    assert_eq!(got[0], "sales/customer", "the term named customer: {got:?}");
    assert!(got.contains(&"receivables_by_customer".to_string()));
    assert!(
        got.contains(&"dolibarr_db/dolibarr.llx_facture".to_string()),
        "found by its description: {got:?}"
    );
    // A synonym in a term's text finds it.
    assert_eq!(keys(&e, "buyer", &|_| true), ["sales/customer"]);
}

#[test]
fn filters_apply_before_ranking() {
    let e = catalog();
    let tables = |i: usize| e[i].facets.kind == "table";
    let got = keys(&e, "customer", &tables);
    assert!(
        got.iter()
            .all(|k| e.iter().find(|x| &x.key == k).unwrap().facets.kind == "table")
    );
    assert_eq!(
        got,
        [
            "dolibarr_db/dolibarr.llx_facture",
            "dolibarr_db/dolibarr.llx_societe"
        ]
    );
}

#[test]
fn an_empty_query_lists_everything_admitted_in_key_order() {
    let e = catalog();
    let got = keys(&e, "", &|i| e[i].facets.kind != "column");
    let mut sorted = got.clone();
    sorted.sort();
    assert_eq!(got, sorted);
    assert_eq!(got.len(), 5);
}

#[test]
fn the_same_query_gives_the_same_order() {
    let e = catalog();
    let first = keys(&e, "third party customer", &|_| true);
    for _ in 0..5 {
        assert_eq!(keys(&e, "third party customer", &|_| true), first);
    }
    // And it does not depend on the order entries were built in.
    let mut reversed = e.clone();
    reversed.reverse();
    assert_eq!(keys(&reversed, "third party customer", &|_| true), first);
}

#[test]
fn among_equal_name_matches_a_table_comes_before_its_columns() {
    let e = vec![
        entry("db/s.invoice_id", "invoice_id", "", "column"),
        entry("db/s.invoice_line", "invoice_line", "", "table"),
        entry("db/s.invoice", "invoice", "", "table"),
    ];
    // The exact name first; then, both names starting with the query, the table before the column.
    assert_eq!(
        keys(&e, "invoice", &|_| true),
        ["db/s.invoice", "db/s.invoice_line", "db/s.invoice_id"]
    );
}
