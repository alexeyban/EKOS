//! Governance domains (RFC 0315 §4): a named part of the estate with owners and stewards, and rules that say which
//! assets belong to it. An admin creates a domain; its membership rules are proposed from structure; the domain's
//! owner confirms them, and the confirmation is bound to a digest of the rules and owners, so a later change leaves
//! the membership proposed again until confirmed. Every asset is in exactly one domain or in `unassigned`.

use crate::assets::{Asset, AssetType, Index, Layer};
use ekos_kir::{KirId, KirObject, ObjectKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

pub const KIND: &str = "GovernDomain";

/// What a rule looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// The asset's bare name (a table's own name, without schema or quotes), as a glob, case ignored.
    Name,
    /// The qualified name, as a glob.
    Qualified,
    /// The system, exactly.
    System,
    /// The layer (`source`, `script`, `bronze`, …), exactly.
    Layer,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Rule {
    pub field: Field,
    pub value: String,
}

impl Rule {
    /// `name:c_invoice*`, `qualified:dolibarr_db/*`, `system:crm_db`, `layer:silver`.
    pub fn parse(s: &str) -> Result<Rule, String> {
        let (f, v) = s
            .split_once(':')
            .ok_or_else(|| format!("`{s}`: a rule is <field>:<value>, e.g. name:c_invoice*"))?;
        let field = match f {
            "name" => Field::Name,
            "qualified" => Field::Qualified,
            "system" => Field::System,
            "layer" => Field::Layer,
            other => {
                return Err(format!(
                    "`{other}`: a rule's field is name, qualified, system or layer"
                ));
            }
        };
        if v.trim().is_empty() {
            return Err(format!("`{s}`: the rule has no value"));
        }
        Ok(Rule {
            field,
            value: v.trim().to_string(),
        })
    }

    pub fn text(&self) -> String {
        let f = match self.field {
            Field::Name => "name",
            Field::Qualified => "qualified",
            Field::System => "system",
            Field::Layer => "layer",
        };
        format!("{f}:{}", self.value)
    }

    pub fn matches(&self, a: &Asset) -> bool {
        match self.field {
            Field::Name => glob(&self.value.to_lowercase(), &bare(&a.name)),
            Field::Qualified => glob(&self.value, &a.qualified_name),
            Field::System => a.system == self.value,
            Field::Layer => layer_name(&a.layer) == self.value,
        }
    }

    /// How specific a rule is: its literal characters. The most specific matching rule decides an asset's domain.
    pub fn specificity(&self) -> usize {
        self.value
            .chars()
            .filter(|c| *c != '*' && *c != '?')
            .count()
    }
}

fn layer_name(l: &Layer) -> String {
    serde_json::to_value(l)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// `*` (any run) and `?` (one character) glob, no classes.
pub fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// The owner's confirmation of a domain's membership: who, when, and the digest it was given for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confirmation {
    pub by: String,
    pub at: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Domain {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Identities: OIDC subjects or group names (G5). No contact details.
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub stewards: Vec<String>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<Confirmation>,
    /// Who made this version (not part of what is confirmed).
    #[serde(default)]
    pub changed_by: String,
}

/// What an asset's page says of its domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DomainFacet {
    pub name: String,
    pub state: State,
    pub owners: Vec<String>,
    pub stewards: Vec<String>,
    /// The rule that put the asset here, and other domains whose rules also matched it.
    pub rule: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also_matched: Vec<String>,
}

pub fn facet(domains: &[Domain], place: &Place) -> Option<DomainFacet> {
    let d = domains.iter().find(|d| d.name == place.domain)?;
    Some(DomainFacet {
        name: d.name.clone(),
        state: d.state(),
        owners: d.owners.clone(),
        stewards: d.stewards.clone(),
        rule: place.rule.clone(),
        also_matched: place.also_matched.clone(),
    })
}

/// Whether a domain's membership is confirmed for its rules and owners as they are now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Proposed,
    Confirmed,
    /// Confirmed once; the rules or owners changed since.
    Stale,
}

impl Domain {
    pub fn id(name: &str) -> KirId {
        KirId(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("https://ekos.dev/ns/govern/domain/{name}").as_bytes(),
        ))
    }

    /// What a confirmation is bound to: the rules and owners, in a canonical order.
    pub fn digest(&self) -> String {
        let mut rules: Vec<String> = self.rules.iter().map(Rule::text).collect();
        rules.sort();
        let mut owners = self.owners.clone();
        owners.sort();
        let text = serde_json::json!({ "rules": rules, "owners": owners }).to_string();
        Uuid::new_v5(&Uuid::NAMESPACE_OID, text.as_bytes()).to_string()
    }

    pub fn state(&self) -> State {
        match &self.confirmation {
            None => State::Proposed,
            Some(c) if c.digest == self.digest() => State::Confirmed,
            Some(_) => State::Stale,
        }
    }

    /// The domain as a ledger object: one id per name; each change is a new version of it.
    pub fn to_object(&self) -> KirObject {
        let mut o = KirObject::new(&self.name, ObjectKind::Custom(KIND.into()));
        o.id = Self::id(&self.name);
        if let Ok(serde_json::Value::Object(m)) = serde_json::to_value(self) {
            o.properties = m.into_iter().filter(|(k, _)| k != "name").collect();
        }
        o
    }

    pub fn from_object(o: &KirObject) -> Option<Domain> {
        if !matches!(&o.kind, ObjectKind::Custom(k) if k == KIND) {
            return None;
        }
        let mut m: serde_json::Map<String, serde_json::Value> =
            o.properties.clone().into_iter().collect();
        m.insert("name".into(), serde_json::Value::String(o.name.clone()));
        serde_json::from_value(serde_json::Value::Object(m)).ok()
    }
}

/// The newest version of every domain among `objects`.
pub fn latest(objects: &[KirObject]) -> Vec<Domain> {
    let mut by_id: HashMap<KirId, &KirObject> = HashMap::new();
    for o in objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == KIND))
    {
        if by_id
            .get(&o.id)
            .is_none_or(|old| o.created_at >= old.created_at)
        {
            by_id.insert(o.id, o);
        }
    }
    let mut out: Vec<Domain> = by_id
        .values()
        .filter_map(|o| Domain::from_object(o))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// One asset's place: its domain, the rule that put it there, and the other domains whose rules also matched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub domain: String,
    pub rule: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also_matched: Vec<String>,
}

/// [`Rule::specificity`] for `max_by_key`, which hands over `&&Rule`.
fn specificity(r: &&Rule) -> usize {
    r.specificity()
}

/// Every asset's domain. A column is where its table is; otherwise the most specific matching rule wins, then
/// the domain's name (so the answer never depends on read order), and the other matches are reported.
pub fn assign(idx: &Index, domains: &[Domain]) -> HashMap<Uuid, Place> {
    let mut out: HashMap<Uuid, Place> = HashMap::new();
    for a in idx
        .assets
        .iter()
        .filter(|a| a.asset_type != AssetType::Column)
    {
        let mut hits: Vec<(usize, &str, &Rule)> = Vec::new();
        for d in domains {
            if let Some(r) = d
                .rules
                .iter()
                .filter(|r| r.matches(a))
                .max_by_key(specificity)
            {
                hits.push((r.specificity(), d.name.as_str(), r));
            }
        }
        hits.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(y.1)));
        if let Some((_, name, rule)) = hits.first() {
            let also_matched = hits.iter().skip(1).map(|h| h.1.to_string()).collect();
            out.insert(
                a.id,
                Place {
                    domain: name.to_string(),
                    rule: rule.text(),
                    also_matched,
                },
            );
        }
    }
    let tables: Vec<(Uuid, Place)> = idx
        .assets
        .iter()
        .filter(|a| a.asset_type == AssetType::Column)
        .filter_map(|c| {
            idx.main_of(&c.object)
                .and_then(|t| out.get(&t.id))
                .map(|p| (c.id, p.clone()))
        })
        .collect();
    out.extend(tables);
    out
}

/// Per domain: assets, and how many of them another domain's rules also matched; plus the unassigned count.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub per_domain: BTreeMap<String, (usize, usize)>,
    pub unassigned: usize,
}

pub fn coverage(idx: &Index, places: &HashMap<Uuid, Place>) -> Coverage {
    let mut c = Coverage::default();
    for a in idx
        .assets
        .iter()
        .filter(|a| !matches!(a.asset_type, AssetType::Column | AssetType::System))
        .filter(|a| a.layer != crate::assets::Layer::External)
    {
        match places.get(&a.id) {
            Some(p) => {
                let e = c.per_domain.entry(p.domain.clone()).or_default();
                e.0 += 1;
                e.1 += usize::from(!p.also_matched.is_empty());
            }
            None => c.unassigned += 1,
        }
    }
    c
}

/// A domain proposed from structure, for an admin to create: a name, the rules, how many assets they take, and
/// where the proposal came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub name: String,
    pub rules: Vec<String>,
    pub assets: usize,
    pub method: &'static str,
}

/// A table's bare name: without a schema and quotes (`"dolibarr"."llx_societe"` → `llx_societe`), lower case.
fn bare(name: &str) -> String {
    name.rsplit('.')
        .next()
        .unwrap_or(name)
        .trim_matches('"')
        .trim_matches('`')
        .to_lowercase()
}

/// Domains proposed from structure:
/// - `module`: the code module that models a table (`ModelTable`: the first directory of the class whose model
///   names it, as Dolibarr's `$table_element`, RFC 0324), one rule per table; not proposed when one module models
///   most tables;
/// - `name_prefix`: a table name's first segment, or its second when one segment covers most tables (`llx_`); its
///   rules take that segment exactly (`llx_facture`, `llx_facture_*`), not a longer word (`llx_facturedet`).
///
/// Counts are distinct table names (a table read from the database and declared in a script is one). A prefix
/// proposal with a module's name is folded into the module's, and tables a module takes are not proposed again.
pub fn suggest(idx: &Index, objects: &[KirObject]) -> Vec<Suggestion> {
    let names: BTreeSet<String> = idx
        .assets
        .iter()
        .filter(|a| {
            matches!(a.asset_type, AssetType::Table | AssetType::View)
                && matches!(a.layer, Layer::Source | Layer::Script)
        })
        .map(|a| bare(&a.name))
        .collect();
    let mut by_name: BTreeMap<String, Suggestion> = BTreeMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();

    let mut modules: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for o in objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Custom(k) if k == "ModelTable"))
    {
        let table = bare(
            o.properties
                .get("table_name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&o.name),
        );
        let path = o
            .properties
            .get("source_path")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if let Some(module) = path
            .split('/')
            .next()
            .filter(|m| !m.is_empty() && path.contains('/'))
        {
            modules.entry(module.to_string()).or_default().insert(table);
        }
    }
    for (module, tables) in modules {
        let matched: BTreeSet<String> = tables.intersection(&names).cloned().collect();
        // A "module" that models most tables is a code bundle, not a business area (iDempiere's
        // `org.adempiere.base` holds every model class).
        if matched.is_empty() || matched.len() * 2 > names.len() {
            continue;
        }
        by_name.insert(
            module.clone(),
            Suggestion {
                name: module,
                rules: matched.iter().map(|n| format!("name:{n}")).collect(),
                assets: matched.len(),
                method: "module",
            },
        );
        taken.extend(matched);
    }

    let segments = |n: &str| n.split('_').map(str::to_string).collect::<Vec<_>>();
    let mut first: BTreeMap<String, usize> = BTreeMap::new();
    for n in &names {
        if let Some(s) = segments(n).first() {
            *first.entry(s.clone()).or_default() += 1;
        }
    }
    let common = first
        .iter()
        .find(|(_, c)| **c * 10 >= names.len() * 8)
        .map(|(s, _)| s.clone());
    let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for n in names.iter().filter(|n| !taken.contains(*n)) {
        let seg = segments(n);
        let key = match &common {
            Some(c) if seg.len() > 1 => Some(format!("{c}_{}", seg[1])),
            Some(_) => None,
            None => seg.first().cloned(),
        };
        if let Some(k) = key {
            groups.entry(k).or_default().insert(n.clone());
        }
    }
    for (prefix, members) in groups.into_iter().filter(|(_, m)| m.len() >= 2) {
        let name = prefix.rsplit('_').next().unwrap_or(&prefix).to_string();
        let rules = vec![format!("name:{prefix}"), format!("name:{prefix}_*")];
        match by_name.get_mut(&name) {
            Some(existing) => {
                for r in rules {
                    if !existing.rules.contains(&r) {
                        existing.rules.push(r);
                    }
                }
                existing.assets += members.len();
            }
            None => {
                by_name.insert(
                    name.clone(),
                    Suggestion {
                        name,
                        rules,
                        assets: members.len(),
                        method: "name_prefix",
                    },
                );
            }
        }
    }
    let mut out: Vec<Suggestion> = by_name.into_values().collect();
    out.sort_by(|a, b| b.assets.cmp(&a.assets).then(a.name.cmp(&b.name)));
    out
}
