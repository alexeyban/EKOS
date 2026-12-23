//! Policies and requests (RFC 0318 §5–6): written as the RFC's YAML, checked against the catalog, approved by a
//! second person and bound to a digest, expired on their date; a request is decided by the owner, never by who raised
//! it, and its approval writes a grant whose author and approver are two people.

use ekos_govern::policies::{
    Act, Context, Policy, PolicyStatus, Request, RequestState, Spec, Target, TargetKind,
    authors_since_approval, latest, may_approve, may_decide, policy_events, request_events,
};
use std::collections::BTreeMap;

/// The RFC's example policy, as the YAML reader hands it over (YAML itself is read by the CLI: `govern_e2e.rs`).
fn spec() -> Spec {
    serde_json::from_value(serde_json::json!({
        "policy": "finance-analysts-read-sales",
        "on": { "product": "sales" },
        "grant": ["read"],
        "to": { "group": "finance-analysts" },
        "mask": { "email": "hash" },
        "min_group_size": 10,
        "expires": "2027-06-30",
    }))
    .unwrap()
}

fn ctx_ok() -> (
    impl Fn(&Target) -> bool,
    impl Fn(&Target) -> Option<Vec<String>>,
) {
    (
        |t: &Target| {
            matches!(t.kind, TargetKind::Product | TargetKind::Asset)
                && (t.name == "sales" || t.name == "db/s.orders")
        },
        |t: &Target| {
            (t.kind == TargetKind::Asset).then(|| vec!["org_id".to_string(), "amount".to_string()])
        },
    )
}

#[test]
fn a_policy_from_the_rfcs_yaml_is_checked_against_the_catalog() {
    let p = Policy::from_spec(spec(), "ann").unwrap();
    assert_eq!(p.on.text(), "product:sales");
    let (exists, columns) = ctx_ok();
    let ctx = Context {
        target_exists: &exists,
        columns: &columns,
        labels: &["email", "phone"],
    };
    assert!(
        p.problems(&ctx, "2026-12-23").is_empty(),
        "{:?}",
        p.problems(&ctx, "2026-12-23")
    );

    let mut bad = p.clone();
    bad.grant = vec!["write".into()];
    bad.mask.insert("salary".into(), "scramble".into());
    bad.min_group_size = Some(1);
    bad.expires = Some("2026-01-01".into());
    bad.row_filter = Some("org_id = 1".into());
    bad.on = Target::parse("product:nowhere").unwrap();
    let problems = bad.problems(&ctx, "2026-12-23").join("\n");
    for expected in [
        "grants `read`",
        "no product:nowhere",
        "mask `scramble`",
        "neither a label nor a column",
        "2 or more",
        "already past",
        "row filter",
    ] {
        assert!(problems.contains(expected), "{expected} in {problems}");
    }
    // Two targets, or none, is refused when reading the spec.
    let mut two = spec();
    two.on = BTreeMap::from([("product".into(), "a".into()), ("asset".into(), "b".into())]);
    assert!(Policy::from_spec(two, "ann").is_err());
}

#[test]
fn an_approval_is_a_second_persons_and_an_edit_leaves_it_changed() {
    let p = Policy::from_spec(spec(), "ann").unwrap();
    assert_eq!(p.status("2026-12-23"), PolicyStatus::Draft);
    let history = vec![p.clone()];
    assert!(may_approve("ann", &authors_since_approval(&history)).is_err());
    assert!(may_approve("lee", &authors_since_approval(&history)).is_ok());

    let mut approved = p.clone();
    approved.approval = Some(Act {
        by: "lee".into(),
        at: "2026-12-23T10:00:00Z".into(),
        digest: p.digest(),
        reason: String::new(),
    });
    assert_eq!(approved.status("2026-12-23"), PolicyStatus::Approved);
    assert_eq!(
        approved.status("2027-07-01"),
        PolicyStatus::Expired,
        "an expired policy grants nothing"
    );

    // Lee edits after approving: Lee may not approve Lee's own edit, Ann may.
    let mut edited = approved.clone();
    edited.author = "lee".into();
    edited.min_group_size = Some(20);
    assert_eq!(edited.status("2026-12-23"), PolicyStatus::Changed);
    let history = vec![p.clone(), approved.clone(), edited.clone()];
    assert!(may_approve("lee", &authors_since_approval(&history)).is_err());
    assert!(may_approve("ann", &authors_since_approval(&history)).is_ok());

    let mut withdrawn = edited.clone();
    withdrawn.withdrawn = Some(Act {
        by: "ann".into(),
        at: "2026-12-24T00:00:00Z".into(),
        digest: String::new(),
        reason: "replaced".into(),
    });
    assert_eq!(withdrawn.status("2026-12-24"), PolicyStatus::Withdrawn);

    let events = policy_events(&[
        ("2026-12-23T09:00:00Z".into(), p),
        ("2026-12-23T10:00:00Z".into(), approved),
        ("2026-12-23T11:00:00Z".into(), edited),
        ("2026-12-24T00:00:00Z".into(), withdrawn),
    ]);
    let whats: Vec<(&str, &str)> = events
        .iter()
        .map(|e| (e.what.as_str(), e.by.as_str()))
        .collect();
    assert_eq!(
        whats,
        [
            ("written", "ann"),
            ("approved", "lee"),
            ("edited", "lee"),
            ("withdrawn", "ann")
        ]
    );
}

#[test]
fn a_request_is_decided_by_the_owner_and_its_grant_has_two_people() {
    let r = Request::new(
        "sam",
        Target::parse("product:sales").unwrap(),
        "quarterly report",
        30,
        "2026-12-23T09:00:00Z",
    )
    .unwrap();
    assert_eq!(r.state("2026-12-23"), RequestState::Requested);
    assert!(Request::new("sam", r.on.clone(), " ", 30, "t").is_err());
    assert!(Request::new("sam", r.on.clone(), "x", 0, "t").is_err());
    assert!(Request::new("sam", r.on.clone(), "x", 400, "t").is_err());

    let owners = vec!["ann".to_string()];
    assert!(
        may_decide("sam", &owners, "sam").is_err(),
        "never the requester"
    );
    assert!(may_decide("lee", &owners, "sam").is_err(), "only the owner");
    assert!(
        may_decide("ann", &[], "sam").is_err(),
        "nobody without an owner"
    );
    assert!(may_decide("ann", &owners, "sam").is_ok());

    let grant = r.grant("ann", "2026-12-23T10:00:00Z", "2027-01-22");
    assert_eq!(grant.author, "sam");
    assert_eq!(grant.approval.as_ref().unwrap().by, "ann");
    assert_eq!(grant.status("2027-01-22"), PolicyStatus::Approved);
    assert_eq!(grant.status("2027-01-23"), PolicyStatus::Expired);
    assert!(
        grant.mask.is_empty(),
        "deny by default keeps labelled columns masked"
    );

    let mut decided = r.clone();
    decided.approved = grant.approval.clone();
    decided.policy = Some(grant.name.clone());
    decided.expires = Some("2027-01-22".into());
    assert_eq!(decided.state("2027-01-22"), RequestState::Approved);
    assert_eq!(decided.state("2027-01-23"), RequestState::Expired);
    let events = request_events(&[r.clone(), decided.clone()]);
    assert_eq!(
        events.iter().map(|e| e.what.as_str()).collect::<Vec<_>>(),
        ["raised", "approved"]
    );

    // Both round-trip through the ledger's objects; the newest version wins.
    let mut older = decided.to_object();
    older.created_at = chrono::DateTime::parse_from_rfc3339("2026-12-23T08:00:00Z")
        .unwrap()
        .into();
    let newer = r.to_object();
    let (_, requests) = latest(&[newer, older, grant.to_object()]);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].state("2026-12-23"), RequestState::Requested);
    let (policies, _) = latest(&[grant.to_object()]);
    assert_eq!(policies[0], grant);
}
