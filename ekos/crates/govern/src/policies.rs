//! Access policies and access requests (RFC 0318 §5–6), as written and decided — not yet enforced (P6.17 compiles
//! them for the SQL endpoint). Pure: the caller supplies the catalog's owners, the date and every version.
//!
//! - A **policy** grants `read` on a product, an asset, a label or a domain to a group, a console role or a person,
//!   with an optional row filter, masks per label or column, a minimum group size for aggregates and an expiry. Its
//!   target's owner writes it; a second person approves it (nobody who wrote a version since the last approval);
//!   the approval is bound to [`Policy::digest`], so an edit leaves it `changed`. An expired policy grants nothing.
//! - A **request** is a person asking for access with a purpose and a duration. The target's owner decides it —
//!   never the requester. An approval writes a time-bound grant policy whose author is the requester and whose
//!   approver is the owner, so the two-person rule holds for it too.

use ekos_kir::{KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

pub const POLICY_KIND: &str = "GovernPolicy";
pub const REQUEST_KIND: &str = "GovernRequest";

/// What enforcing a policy needs, said wherever a policy is shown.
pub const NOT_ENFORCED: &str = "enforced where compiled: the SQL endpoint applies the approved policies (row filters, column masks, labelled columns masked unless granted) once `lakehouse policies compile` has written its file, Superset reads the endpoint as each person's role and `lakehouse dashboards access` keeps its roles; not enforced yet: min_group_size, an audit fact per access decision, the gold publication check";

/// Masks a policy can ask for (RFC 0318 §5).
pub const MASKS: &[&str] = &["null", "hash", "partial", "none"];
/// Console roles a policy can name (RFC 0315 G5); anything else is an OIDC group or a person.
pub const ROLES: &[&str] = &["viewer", "operator", "reviewer", "admin"];
pub const MAX_REQUEST_DAYS: u32 = 365;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Product,
    Asset,
    Label,
    Domain,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Target {
    pub kind: TargetKind,
    pub name: String,
}

impl Target {
    /// `product:<name>`, `asset:<qualified name>`, `label:<name>`, `domain:<name>`.
    pub fn parse(s: &str) -> Result<Target, String> {
        let (k, name) = s.split_once(':').ok_or_else(|| {
            format!("`{s}`: a target is product:, asset:, label: or domain: and a name")
        })?;
        let kind = match k {
            "product" => TargetKind::Product,
            "asset" => TargetKind::Asset,
            "label" => TargetKind::Label,
            "domain" => TargetKind::Domain,
            _ => {
                return Err(format!(
                    "`{k}`: a target is a product, an asset, a label or a domain"
                ));
            }
        };
        let name = name.trim();
        if name.is_empty() {
            return Err("a target needs a name".into());
        }
        Ok(Target {
            kind,
            name: name.to_string(),
        })
    }

    pub fn text(&self) -> String {
        let k = match self.kind {
            TargetKind::Product => "product",
            TargetKind::Asset => "asset",
            TargetKind::Label => "label",
            TargetKind::Domain => "domain",
        };
        format!("{k}:{}", self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GranteeKind {
    Group,
    Role,
    Person,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grantee {
    pub kind: GranteeKind,
    pub name: String,
}

impl Grantee {
    /// `group:<name>`, `role:<console role>`, `person:<identity>`.
    pub fn parse(s: &str) -> Result<Grantee, String> {
        let (k, name) = s
            .split_once(':')
            .ok_or_else(|| format!("`{s}`: a grantee is group:, role: or person: and a name"))?;
        let kind = match k {
            "group" => GranteeKind::Group,
            "role" => GranteeKind::Role,
            "person" => GranteeKind::Person,
            _ => return Err(format!("`{k}`: a grantee is a group, a role or a person")),
        };
        let name = name.trim();
        if name.is_empty() {
            return Err("a grantee needs a name".into());
        }
        Ok(Grantee {
            kind,
            name: name.to_string(),
        })
    }
}

/// A person's act on a version: who, when, and what it was bound to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Act {
    pub by: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub digest: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// The YAML a policy is written in (RFC 0318 §5): `policy`, `on` (one of product/asset/label/domain), `grant`,
/// `to` (one of group/role/person), and the optional `row_filter`, `mask`, `min_group_size`, `expires`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub policy: String,
    pub on: BTreeMap<String, String>,
    #[serde(default)]
    pub grant: Vec<String>,
    pub to: BTreeMap<String, String>,
    #[serde(default)]
    pub row_filter: Option<String>,
    #[serde(default)]
    pub mask: BTreeMap<String, String>,
    #[serde(default)]
    pub min_group_size: Option<u32>,
    #[serde(default)]
    pub expires: Option<String>,
}

fn one(field: &str, m: &BTreeMap<String, String>) -> Result<String, String> {
    match m.iter().collect::<Vec<_>>().as_slice() {
        [(k, v)] => Ok(format!("{k}:{v}")),
        _ => Err(format!("`{field}` names exactly one {field}")),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub name: String,
    pub on: Target,
    pub grant: Vec<String>,
    pub to: Grantee,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_filter: Option<String>,
    /// Label or column → `null`, `hash`, `partial` or `none` (`none`: shown in clear).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mask: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_group_size: Option<u32>,
    /// `YYYY-MM-DD`: the last day it grants anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    /// Who wrote this version.
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Act>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<Act>,
    /// The request whose approval wrote it, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_request: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyStatus {
    Draft,
    Approved,
    /// Approved once; edited since. The approved version is in the history.
    Changed,
    Expired,
    Withdrawn,
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && (1..=12).contains(&s[5..7].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&s[8..10].parse::<u32>().unwrap_or(0))
}

/// A policy's name: lower case letters, digits, `-`, `_` and `.`, starting with a letter or digit.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// What a policy is checked against: the catalog as it is now.
pub struct Context<'a> {
    pub target_exists: &'a dyn Fn(&Target) -> bool,
    /// The target's columns when it is a table, else `None` (masks and filters are then not checked by column).
    pub columns: &'a dyn Fn(&Target) -> Option<Vec<String>>,
    pub labels: &'a [&'a str],
}

impl Policy {
    pub fn id(name: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/policy/{name}").as_bytes(),
        ))
    }

    pub fn from_spec(spec: Spec, author: &str) -> Result<Policy, String> {
        Ok(Policy {
            name: spec.policy.trim().to_string(),
            on: Target::parse(&one("on", &spec.on)?)?,
            grant: if spec.grant.is_empty() {
                vec!["read".into()]
            } else {
                spec.grant
            },
            to: Grantee::parse(&one("to", &spec.to)?)?,
            row_filter: spec
                .row_filter
                .map(|f| f.trim().to_string())
                .filter(|f| !f.is_empty()),
            mask: spec.mask,
            min_group_size: spec.min_group_size,
            expires: spec.expires,
            author: author.to_string(),
            approval: None,
            withdrawn: None,
            from_request: None,
        })
    }

    /// What an approval is bound to: everything that decides access. Not who wrote it or decided it.
    pub fn digest(&self) -> String {
        let text = serde_json::json!({
            "on": self.on, "grant": self.grant, "to": self.to, "row_filter": self.row_filter, "mask": self.mask,
            "min_group_size": self.min_group_size, "expires": self.expires,
        })
        .to_string();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, text.as_bytes()).to_string()
    }

    /// The status on `today` (`YYYY-MM-DD`).
    pub fn status(&self, today: &str) -> PolicyStatus {
        if self.withdrawn.is_some() {
            return PolicyStatus::Withdrawn;
        }
        if self.expires.as_deref().is_some_and(|e| e < today) {
            return PolicyStatus::Expired;
        }
        match &self.approval {
            None => PolicyStatus::Draft,
            Some(a) if a.digest == self.digest() => PolicyStatus::Approved,
            Some(_) => PolicyStatus::Changed,
        }
    }

    /// Every problem with the policy as written; empty when it may be saved.
    pub fn problems(&self, ctx: &Context, today: &str) -> Vec<String> {
        let mut out = Vec::new();
        if !valid_name(&self.name) {
            out.push("a policy's name is lower case letters, digits, `-`, `_` and `.`".into());
        }
        if self.grant != ["read"] {
            out.push("a policy grants `read` and nothing else".into());
        }
        if !(ctx.target_exists)(&self.on) {
            out.push(format!("no {} in the catalog", self.on.text()));
        }
        if self.to.kind == GranteeKind::Role && !ROLES.contains(&self.to.name.as_str()) {
            out.push(format!(
                "`{}` is no console role ({})",
                self.to.name,
                ROLES.join(", ")
            ));
        }
        let columns = (ctx.columns)(&self.on);
        for (k, m) in &self.mask {
            if !MASKS.contains(&m.as_str()) {
                out.push(format!("mask `{m}` for {k}: one of {}", MASKS.join(", ")));
            }
            let known = ctx.labels.contains(&k.as_str())
                || columns.as_ref().is_some_and(|c| c.iter().any(|x| x == k));
            if !known {
                out.push(format!(
                    "`{k}` is neither a label nor a column of {}",
                    self.on.name
                ));
            }
        }
        if self.min_group_size.is_some_and(|n| n < 2) {
            out.push("min_group_size is 2 or more".into());
        }
        match self.expires.as_deref() {
            Some(e) if !is_date(e) => out.push(format!("expires `{e}`: a date, YYYY-MM-DD")),
            Some(e) if e < today => out.push(format!("expires {e}: already past")),
            _ => {}
        }
        if self.row_filter.is_some() && self.on.kind != TargetKind::Asset {
            out.push(
                "a row filter is written for one table: the policy's target is an asset".into(),
            );
        }
        out
    }

    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(&self.name, ObjectKind::Custom(POLICY_KIND.into()));
        o.id = Self::id(&self.name);
        if let Ok(Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().filter(|(k, _)| k != "name").collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Policy> {
        from_object(o, POLICY_KIND)
    }
}

/// Who may approve a policy: a person, who wrote no version since the last approval (the two-person rule).
pub fn may_approve(by: &str, authors_since_approval: &[String]) -> Result<(), String> {
    if authors_since_approval.iter().any(|a| a == by) {
        return Err(format!(
            "{by} wrote this policy (or a version since its last approval): a second person approves it"
        ));
    }
    Ok(())
}

/// The authors of every version written after the last approved one (all of them when none was approved);
/// `history` is oldest first.
pub fn authors_since_approval(history: &[Policy]) -> Vec<String> {
    let start = history
        .iter()
        .rposition(|p| p.approval.as_ref().is_some_and(|a| a.digest == p.digest()))
        .map_or(0, |i| i + 1);
    let mut out: Vec<String> = Vec::new();
    for p in &history[start..] {
        if !out.contains(&p.author) {
            out.push(p.author.clone());
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub requester: String,
    pub on: Target,
    pub purpose: String,
    pub days: u32,
    pub raised_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<Act>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Act>,
    /// The grant policy the approval wrote, and its last day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    Requested,
    Approved,
    Refused,
    Expired,
}

impl Request {
    pub fn new(
        requester: &str,
        on: Target,
        purpose: &str,
        days: u32,
        raised_at: &str,
    ) -> Result<Request, String> {
        if purpose.trim().is_empty() {
            return Err("a request says its purpose".into());
        }
        if !(1..=MAX_REQUEST_DAYS).contains(&days) {
            return Err(format!("a request lasts 1 to {MAX_REQUEST_DAYS} days"));
        }
        let id = Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!(
                "https://ekos.dev/ns/govern/request/{requester}/{}/{raised_at}",
                on.text()
            )
            .as_bytes(),
        )
        .to_string();
        Ok(Request {
            id,
            requester: requester.to_string(),
            on,
            purpose: purpose.trim().to_string(),
            days,
            raised_at: raised_at.to_string(),
            approved: None,
            refused: None,
            policy: None,
            expires: None,
        })
    }

    pub fn state(&self, today: &str) -> RequestState {
        if self.refused.is_some() {
            return RequestState::Refused;
        }
        match (&self.approved, self.expires.as_deref()) {
            (Some(_), Some(e)) if e < today => RequestState::Expired,
            (Some(_), _) => RequestState::Approved,
            (None, _) => RequestState::Requested,
        }
    }

    /// The name of the grant an approval writes.
    pub fn grant_name(&self) -> String {
        format!("request-{}", &self.id[..8])
    }

    /// The grant policy for an approval by `by` on `at`, lasting until `expires` (`YYYY-MM-DD`): author the
    /// requester, approver the owner. No masks: deny by default keeps labelled columns masked.
    pub fn grant(&self, by: &str, at: &str, expires: &str) -> Policy {
        let mut p = Policy {
            name: self.grant_name(),
            on: self.on.clone(),
            grant: vec!["read".into()],
            to: Grantee {
                kind: GranteeKind::Person,
                name: self.requester.clone(),
            },
            row_filter: None,
            mask: BTreeMap::new(),
            min_group_size: None,
            expires: Some(expires.to_string()),
            author: self.requester.clone(),
            approval: None,
            withdrawn: None,
            from_request: Some(self.id.clone()),
        };
        p.approval = Some(Act {
            by: by.to_string(),
            at: at.to_string(),
            digest: p.digest(),
            reason: String::new(),
        });
        p
    }

    pub fn object_id(id: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/request-object/{id}").as_bytes(),
        ))
    }

    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(&self.id, ObjectKind::Custom(REQUEST_KIND.into()));
        o.id = Self::object_id(&self.id);
        if let Ok(Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Request> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == REQUEST_KIND) {
            return None;
        }
        serde_json::from_value(Value::Object(o.properties.clone().into_iter().collect())).ok()
    }
}

/// Who decides a request: the target's owners, never the requester.
pub fn may_decide(by: &str, owners: &[String], requester: &str) -> Result<(), String> {
    if by == requester {
        return Err("a request is decided by the owner, never by who raised it".into());
    }
    if owners.is_empty() {
        return Err("nobody may decide it yet: the target has no owner".into());
    }
    if !owners.iter().any(|o| o == by) {
        return Err(format!("only {} may decide it", owners.join(", ")));
    }
    Ok(())
}

fn from_object<T: for<'de> Deserialize<'de>>(o: &KirObject, kind: &str) -> Option<T> {
    if !matches!(&o.kind, ObjectKind::Custom(k) if k == kind) {
        return None;
    }
    let mut m: serde_json::Map<String, Value> = o.properties.clone().into_iter().collect();
    m.insert("name".into(), Value::String(o.name.clone()));
    serde_json::from_value(Value::Object(m)).ok()
}

/// The newest version of every policy and every request.
pub fn latest(objects: &[KirObject]) -> (Vec<Policy>, Vec<Request>) {
    let mut by_id: HashMap<KirId, &KirObject> = HashMap::new();
    for o in objects.iter().filter(
        |o| matches!(&o.kind, ObjectKind::Custom(k) if k == POLICY_KIND || k == REQUEST_KIND),
    ) {
        if by_id
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            by_id.insert(o.id, o);
        }
    }
    let mut policies: Vec<Policy> = by_id
        .values()
        .filter_map(|o| Policy::from_object(o))
        .collect();
    let mut requests: Vec<Request> = by_id
        .values()
        .filter_map(|o| Request::from_object(o))
        .collect();
    policies.sort_by(|a, b| a.name.cmp(&b.name));
    requests.sort_by(|a, b| b.raised_at.cmp(&a.raised_at).then(a.id.cmp(&b.id)));
    (policies, requests)
}

/// One line of the audit view: who did what, when, to which policy or request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    pub at: String,
    pub by: String,
    pub subject: String,
    pub what: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// The audit trail of one policy from its versions (oldest first, each with the time it was written).
pub fn policy_events(history: &[(String, Policy)]) -> Vec<Event> {
    let mut out = Vec::new();
    let mut prev: Option<&Policy> = None;
    for (at, p) in history {
        let subject = format!("policy {}", p.name);
        let event = |by: &str, at: &str, what: &str, detail: String| Event {
            at: at.to_string(),
            by: by.to_string(),
            subject: subject.clone(),
            what: what.to_string(),
            detail,
        };
        let content_changed = prev.is_none_or(|q| q.digest() != p.digest());
        if content_changed {
            let what = if prev.is_none() { "written" } else { "edited" };
            // A request's grant is written by the owner's approval: it dates from that act, not from the append.
            let at = match (&p.from_request, &p.approval, prev) {
                (Some(_), Some(a), None) => a.at.as_str(),
                _ => at.as_str(),
            };
            out.push(event(
                &p.author,
                at,
                what,
                format!(
                    "grants read on {} to {:?} {}",
                    p.on.text(),
                    p.to.kind,
                    p.to.name
                )
                .to_lowercase(),
            ));
        }
        if let Some(a) = &p.approval
            && prev.is_none_or(|q| q.approval.as_ref() != Some(a))
        {
            let detail = p
                .from_request
                .as_ref()
                .map(|r| format!("by approving request {r}"))
                .unwrap_or_default();
            out.push(event(&a.by, &a.at, "approved", detail));
        }
        if let Some(w) = &p.withdrawn
            && prev.is_none_or(|q| q.withdrawn.is_none())
        {
            out.push(event(&w.by, &w.at, "withdrawn", w.reason.clone()));
        }
        prev = Some(p);
    }
    out
}

/// Where an event goes among events at the same time: what is acted on before the act.
pub fn rank(what: &str) -> u8 {
    match what {
        "raised" | "written" => 0,
        "edited" => 1,
        "approved" | "refused" => 2,
        _ => 3,
    }
}

/// The audit trail of one request from its versions.
pub fn request_events(history: &[Request]) -> Vec<Event> {
    let mut out = Vec::new();
    let Some(first) = history.first() else {
        return out;
    };
    let subject = format!("request {}", first.id);
    out.push(Event {
        at: first.raised_at.clone(),
        by: first.requester.clone(),
        subject: subject.clone(),
        what: "raised".into(),
        detail: format!(
            "{} for {} days: {}",
            first.on.text(),
            first.days,
            first.purpose
        ),
    });
    if let Some(last) = history.last() {
        if let Some(a) = &last.approved {
            out.push(Event {
                at: a.at.clone(),
                by: a.by.clone(),
                subject: subject.clone(),
                what: "approved".into(),
                detail: format!(
                    "grant {} until {}",
                    last.policy.clone().unwrap_or_default(),
                    last.expires.clone().unwrap_or_default()
                ),
            });
        }
        if let Some(r) = &last.refused {
            out.push(Event {
                at: r.at.clone(),
                by: r.by.clone(),
                subject,
                what: "refused".into(),
                detail: r.reason.clone(),
            });
        }
    }
    out
}
