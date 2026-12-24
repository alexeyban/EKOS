//! ekos-govern (RFC 0315–0318): the governance catalog as views over the EKOS ledger. Pure: objects and
//! relationships in, assets and facets out. It opens no store and reads no file; `ekos-read` feeds it through the
//! (possibly scoped) store, so a reader's scope applies to every asset (RFC 0181).

pub mod assets;
pub mod compile;
pub mod domains;
pub mod facets;
pub mod glossary;
pub mod health;
pub mod labels;
pub mod lineage;
pub mod openlineage;
pub mod policies;
pub mod products;
pub mod quality;
pub mod search;

pub use assets::{Asset, AssetType, Index};

/// The custom kinds ekos-govern writes (RFC 0315 §4, RFC 0316, RFC 0318). Their rows are in
/// `ekos_kir::custom_kinds::REGISTRY`; a test holds the two lists equal.
pub const KINDS: &[&str] = &[
    "GovernDomain",
    "GovernTerm",
    "GovernLabel",
    "GovernRule",
    "GovernProduct",
    "GovernPolicy",
    "GovernRequest",
];
