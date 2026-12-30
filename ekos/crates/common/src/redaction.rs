//! Global secrets/PII redaction (RFC 0043) — a baseline content filter EKOS applies at every
//! point raw file content enters the pipeline (`ekos build`'s observation artifacts, `ekos
//! recover`'s direct file reads), so no analyzer or future connector can forget to sanitize its
//! own output before it lands in the append-only ledger, which has no delete path.
//!
//! Deliberately a fixed, transparent table of well-known secret *shapes* — the same "not
//! exhaustive, cheap, easy to extend by adding a row" spirit `dependency_analyzer.rs` (RFC 0019)
//! already uses — not a statistical/entropy-based scanner. It is a baseline floor, not a
//! guarantee of zero leakage: a secret that matches none of these shapes will not be caught.
//!
//! Two independent mechanisms:
//! - [`redact`]/[`redact_json`] replace a matched secret span with `[REDACTED:<label>]`, keeping
//!   the rest of the content's structure intact.
//! - [`is_excluded_path`] flags whole files (by name, e.g. `.env`, `*.pem`) that are almost
//!   entirely secret material with no useful non-secret structure worth keeping — callers should
//!   skip reading/observing these files at all rather than redact them.
//!
//! On by default and not fully disable-able by config (RFC 0043's explicit "global limitation"
//! requirement) — [`RedactionConfig`] can only *add* patterns/exclusions on top of the built-in
//! baseline, never remove from it.

use std::sync::OnceLock;

use regex::Regex;

/// One built-in detection rule: a compiled regex plus the short label used in the redaction
/// placeholder, so redacted content still says *what kind* of secret was there without ever
/// containing the secret itself.
struct SecretPattern {
    label: &'static str,
    regex_src: &'static str,
    /// When true, a match whose `value` capture group is a dotted chain of plain identifiers
    /// (e.g. `settings.azure_openai_api_key`) is left untouched instead of redacted — real
    /// second-order finding (see `looks_like_code_reference`'s doc comment): only
    /// `generic-assigned-secret` sets this, since its unprefixed vendor-agnostic shape is the one
    /// pattern here that can't tell "a literal secret value" from "a reference to a variable/
    /// attribute that merely has a secret-sounding name" (`api_key=settings.azure_openai_api_key`
    /// is real, common code, not a secret).
    skip_dotted_identifier_refs: bool,
}

const BUILTIN_SECRET_PATTERNS: &[SecretPattern] = &[
    // RFC 0200: Pentaho/Kettle writes connection passwords as `Encrypted <hex>` — a fixed-key
    // obfuscation anyone can reverse, so the string is the password. First,
    // so `generic-assigned-secret` does not take the word `Encrypted` as the value. It appears in `.ktr`/`.kjb`
    // `<password>` elements, `shared.xml`, `kettle.properties` and repository exports.
    SecretPattern {
        label: "kettle-encrypted-password",
        regex_src: r"\bEncrypted\s+[0-9a-fA-F]{8,}",
        skip_dotted_identifier_refs: false,
    },
    // RFC 0262: Talend encrypts context and component passwords with a key shipped in Studio,
    // so the string is as good as the password. First, before any pattern that would take part
    // of it.
    SecretPattern {
        label: "talend-encrypted-value",
        // Also `enc:routine.…` (a routine's own key) and the Java-properties form Studio writes into
        // generated context files, `enc\:routine.encryption.key.v1\:…`.
        regex_src: r"enc\\?:[a-z]+\.encryption\.key\.v\d+\\?:[A-Za-z0-9+/=_-]+",
        skip_dotted_identifier_refs: false,
    },
    // RFC 0262: the key itself, as Studio copies it into a project's generated code
    // (`routines/system/keys.properties`: `routine.encryption.key.v1=<key>`). It decrypts every
    // `enc:` value above.
    SecretPattern {
        label: "talend-encryption-key",
        regex_src: r"(?m)\b[a-z]+\.encryption\.key\.v\d+\s*[=:]\s*(?P<value_bare>[^\s\[][^\s]*)",
        skip_dotted_identifier_refs: false,
    },
    // RFC 0262: a Talend password stated in plain text, as a component parameter
    // (`field="PASSWORD" name="PASS" value="…"`) or a context parameter (`type="id_Password" …
    // value="…"`). Only the value is replaced; a `context.x` reference is a name, kept. A value
    // already replaced (`[REDACTED:…]`) is left as it is.
    SecretPattern {
        label: "talend-password-parameter",
        regex_src: r#"(?:field="PASSWORD"|type="id_Password")[^>]*?\svalue="(?P<value_bare>[^"\[][^"]*)""#,
        skip_dotted_identifier_refs: true,
    },
    // RFC 0262: a password as an XML attribute (`password="…"` in `talend.project`,
    // `Password="…"` in a Talend connection item, `rawPassword`, `pass`).
    SecretPattern {
        label: "xml-password-attribute",
        regex_src: r#"(?i)\s(?:[A-Za-z_]*pass(?:word|wd)|pass)="(?P<value_bare>[^"\[][^"]*)""#,
        skip_dotted_identifier_refs: true,
    },
    SecretPattern {
        label: "aws-access-key-id",
        regex_src: r"AKIA[0-9A-Z]{16}",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "github-token",
        regex_src: r"gh[pousr]_[A-Za-z0-9]{36,}",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "slack-token",
        regex_src: r"xox[baprs]-[0-9A-Za-z-]{10,}",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "google-api-key",
        regex_src: r"AIza[0-9A-Za-z\-_]{35}",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "stripe-key",
        regex_src: r"sk_(live|test)_[0-9a-zA-Z]{16,}",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "private-key-block",
        regex_src: r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
        skip_dotted_identifier_refs: false,
    },
    SecretPattern {
        label: "jwt",
        regex_src: r"eyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}",
        skip_dotted_identifier_refs: false,
    },
    // The same assignment with a type between the name and a quoted value: `API_KEY: &str = "…"`,
    // `password: str = "…"`, `secret: string = '…'`. The next pattern reads the type as the value
    // and never reaches the literal, so these went into the ledger as written (RFC 0329).
    SecretPattern {
        label: "generic-assigned-secret",
        regex_src: r#"(?i)\b(?:[A-Za-z0-9]+[_-])*(?:api[_-]?key|secret|passwd|password|access[_-]?key|auth[_-]?token)\b\s*:(?:[^=\n"'`;{}]|'[a-z_]+\s){1,80}=\s*(?:"(?P<value_dq>[A-Za-z0-9/+_\-.]{8,})"|'(?P<value_sq>[A-Za-z0-9/+_\-.]{8,})')"#,
        skip_dotted_identifier_refs: true,
    },
    // Generic "key/secret/password/token = value" assignment — catches project-specific secrets
    // that don't match a known vendor prefix. The whole match (including the key name) is
    // replaced; we don't need to preserve "password:" text, and over-redacting here is safer
    // than under-redacting — *except* for the one real false-positive class found live against a
    // real project (`pdf-reader`'s `services/ai_service.py`, 2026-08-24): a keyword argument like
    // `api_key=settings.azure_openai_api_key` is a reference to a config value, not a secret
    // literal, and the previous version of this regex would truncate its match at the first `.`
    // (outside the old char class) and splice in a colon-bearing `[REDACTED:...]` placeholder mid-
    // expression — corrupting the source badly enough that the whole file failed to parse and
    // silently dropped every real symbol/import it defined. `value` now includes `.` so a dotted
    // reference is captured whole, and `skip_dotted_identifier_refs` (see `redact`) leaves it
    // untouched entirely rather than redacting a non-secret and breaking the file either way.
    //
    // A second, independent real bug found live 2026-08-25/26 (this file's *own* test fixtures,
    // re-running `ekos recover` against EKOS's own repository): the old `['"]?` on each side of
    // `value` matched *independently* — a real value with no leading quote (`api_key=1.2.3.4-not-
    // an-identifier`, this file's own `redacts_ip_like_value_that_is_not_a_dotted_identifier`
    // test) could still have a trailing `['"]?` consume a real, syntactically-necessary closing
    // quote sitting right after it (e.g. inside `redact("api_key=1.2.3.4-not-an-identifier", ...)`)
    // — an *asymmetric* quote consumption the `regex` crate has no backreference support to
    // prevent directly (`(['"]?)...\1` isn't expressible: this crate is a non-backtracking DFA
    // engine). The replacement text never restores what it ate, so the file's own closing `"`
    // silently vanished, leaving every subsequent line swallowed into one unterminated string
    // literal — the same `RUST003`/"cannot parse string into token stream" failure mode as the
    // first bug, from a different regex mechanism. Fixed with an explicit alternation instead of
    // two independent optionals: `"value"` (both quotes, matched as one unit) or `'value'` (both
    // single quotes) or bare `value` (no quotes at all) — never one quote without its pair, so a
    // quote can only ever be consumed alongside its real matching partner.
    //
    // A third, independent real bug found in the same live run (EKOS's own
    // `crates/marketing/src/oauth1.rs` test fixtures): the label alternation had no word-boundary
    // guard at all, so `secret` matched as a bare *substring* inside a longer real identifier —
    // `api_secret: "consumer-secret".to_string()` matched starting mid-identifier at "secret"
    // (the `api_` prefix was never part of the match), leaving the redacted line reading
    // `api_[REDACTED:...].to_string()` — syntactically `api_` immediately followed by `[...]`,
    // which `syn` parses as an array-index expression on an identifier `api_`, not a struct-
    // literal field initializer, and fails with "expected identifier or integer". A first fix
    // (requiring a real `\b` immediately on both sides of the bare alternatives) overcorrected:
    // it stopped `api_secret`/`access_token_secret` from matching *at all*, since `\b` never
    // fires between two word characters (`_` and `s`) — real compound field names ending in
    // `secret`/`password`/... are exactly as real a target as `api_key`/`access_key` (already
    // explicit compounds in this same list) and must still redact. Fixed properly:
    // `(?:[A-Za-z0-9]+[_-])*` consumes zero or more real leading `word_`/`word-` segments as part
    // of the match itself (not asserted — a `\b` at the very start still guards against starting
    // mid-identifier), so `access_token_secret` matches its *whole* real identifier, never a
    // fragment of it either way.
    SecretPattern {
        label: "generic-assigned-secret",
        regex_src: r#"(?i)\b(?:[A-Za-z0-9]+[_-])*(?:api[_-]?key|secret|passwd|password|access[_-]?key|auth[_-]?token)\b\s*[:=]\s*(?:"(?P<value_dq>[A-Za-z0-9/+_\-.]{8,})"|'(?P<value_sq>[A-Za-z0-9/+_\-.]{8,})'|(?P<value_bare>[A-Za-z0-9/+_\-.]{8,}))"#,
        skip_dotted_identifier_refs: true,
    },
    // RFC 0200: a password stated as an XML element (`<password>s3cret</password>`,
    // `<httpPassword>…`, `<proxy_password>…`). `generic-assigned-secret` needs `:`/`=`, which XML
    // never has. Only the element's text is replaced, so the document still parses.
    SecretPattern {
        label: "xml-password-element",
        regex_src: r"(?i)<[A-Za-z_]*pass(?:word|wd)[A-Za-z_]*>(?P<value_bare>[^<]+)</",
        skip_dotted_identifier_refs: false,
    },
];

/// The one real captured value out of `generic-assigned-secret`'s three mutually-exclusive
/// quote-shape alternatives (`value_dq`/`value_sq`/`value_bare` — see that pattern's own comment
/// for why there are three instead of one `['"]?value['"]?`). Every other built-in pattern has no
/// named group at all, so this is only ever consulted when `skip_dotted_identifier_refs` is set.
fn captured_value<'a>(caps: &'a regex::Captures) -> Option<regex::Match<'a>> {
    caps.name("value_dq")
        .or_else(|| caps.name("value_sq"))
        .or_else(|| caps.name("value_bare"))
}

/// Files whose names match one of these globs are excluded from observation entirely — near-100%
/// secret material, no useful non-secret structure worth redacting-and-keeping.
const BUILTIN_EXCLUDED_GLOBS: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.pfx",
    "*.p12",
    "id_rsa",
    "id_rsa.*",
    "id_ed25519",
    "id_ed25519.*",
    "*.ppk",
    "credentials",
    "credentials.json",
    ".npmrc",
    ".netrc",
    ".pgpass",
    "*.jks",
    "*.keystore",
];

fn compiled_builtin_patterns() -> &'static [(&'static str, Regex, bool)] {
    static COMPILED: OnceLock<Vec<(&str, Regex, bool)>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        BUILTIN_SECRET_PATTERNS
            .iter()
            .map(|p| {
                (
                    p.label,
                    Regex::new(p.regex_src).expect("built-in redaction pattern must compile"),
                    p.skip_dotted_identifier_refs,
                )
            })
            .collect()
    })
}

/// True when `value` is a dotted chain of plain code identifiers (e.g.
/// `settings.azure_openai_api_key`, `os.environ`) — how source code refers to a *variable*,
/// never how a real literal secret value looks (a real key/token is one contiguous alphanumeric/
/// base64-ish run; it doesn't contain a `.` splitting it into valid-identifier segments). Used
/// only by patterns with `skip_dotted_identifier_refs` set, so this never weakens a pattern
/// matching an actual known secret shape (AWS/GitHub/Slack/... keys can't look like this).
fn looks_like_code_reference(value: &str) -> bool {
    value.contains('.')
        && value.split('.').all(|segment| {
            let mut chars = segment.chars();
            matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// True when `text` holds a placeholder [`redact`] wrote, in either form.
pub fn is_redacted(text: &str) -> bool {
    text.contains("[REDACTED") || text.contains("REDACTED_generic_assigned_secret")
}

fn is_identifier(value: &str) -> bool {
    !value.starts_with(|c: char| c.is_ascii_digit())
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Types that exist to hold a secret. As a value none of them is one.
const SECRET_TYPES: &[&str] = &[
    "SecretString",
    "SecretStr",
    "SecretBytes",
    "SecretVec",
    "SecretBox",
];

/// True when the unquoted `value` is a type or a variable by the grammar of the line it is on, so
/// it cannot be a literal secret. `name` is where the secret-sounding name starts.
///
/// Three forms, each one that a configuration file, a connection string or prose does not have:
/// - `name: Type = …` — a typed declaration, the type written with a capital or `_`;
/// - `let` / `const` / `static` / `pub` directly before the name. A language that has these writes
///   a literal in quotes, and a quoted value never gets here;
/// - `name: SecretString` and the other [`SECRET_TYPES`].
///
/// Text inside a string literal or a comment is never a declaration (`let url = "…;password=…"`). Everything
/// else that is unquoted, `password: Something` above all, is still redacted: in YAML it is one.
fn is_declaration(content: &str, name: usize, value: &regex::Match) -> bool {
    if !is_identifier(value.as_str()) {
        return false;
    }
    let line_start = content[..name].rfind('\n').map_or(0, |i| i + 1);
    let before = &content[line_start..name];
    if before.contains(['"', '\'', '`', '#']) || before.contains("//") || before.contains("--") {
        return false;
    }
    let typed = content[name..value.start()].trim_end().ends_with(':');
    let after = content[value.end()..].trim_start_matches([' ', '\t']);
    let named_as_type = value
        .as_str()
        .starts_with(|c: char| c.is_ascii_uppercase() || c == '_');
    if typed && named_as_type && after.starts_with('=') && !after.starts_with("==") {
        return true;
    }
    if typed && SECRET_TYPES.contains(&value.as_str()) {
        return true;
    }
    static KEYWORD: OnceLock<Regex> = OnceLock::new();
    KEYWORD
        .get_or_init(|| {
            Regex::new(r"^\s*(?:pub(?:\([a-z: ]+\))?\s+)?(?:(?:let|const|static)\s+(?:mut\s+)?)?$")
                .expect("valid declaration regex")
        })
        .is_match(before)
        && !before.trim().is_empty()
}

/// Additive-only extension of the built-in baseline (RFC 0043's `[security]` `ekos.toml`
/// section) — there is deliberately no way to disable or remove a built-in pattern/exclusion.
#[derive(Debug, Clone, Default)]
pub struct RedactionConfig {
    /// (label, regex source) pairs merged with the built-in secret-pattern table.
    pub extra_patterns: Vec<(String, String)>,
    /// Filename globs merged with the built-in fully-excluded-file table.
    pub extra_excluded_globs: Vec<String>,
}

/// Whether the file at `rel_path` should be excluded from observation entirely. Each glob is
/// checked against both the bare file name (so a name-only baseline pattern like `.env` matches
/// regardless of which directory the file lives in) and the full relative path (so a
/// config-supplied pattern can scope to a specific directory, e.g. `secrets/*.yaml`).
pub fn is_excluded_path(rel_path: &str, config: &RedactionConfig) -> bool {
    let file_name = std::path::Path::new(rel_path)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(rel_path);

    BUILTIN_EXCLUDED_GLOBS
        .iter()
        .copied()
        .chain(config.extra_excluded_globs.iter().map(String::as_str))
        .any(|pat| {
            glob::Pattern::new(pat)
                .map(|p| p.matches(file_name) || p.matches(rel_path))
                .unwrap_or(false)
        })
}

/// Replaces every match of every built-in pattern, plus every valid `config.extra_patterns`
/// regex, with `[REDACTED:<label>]`. An invalid regex in `extra_patterns` is skipped silently
/// (config-driven, so a typo there must not be able to disable the built-in baseline by erroring
/// out the whole call).
pub fn redact(content: &str, config: &RedactionConfig) -> String {
    let mut out = redact_json_attributes(content);
    for (label, regex, skip_dotted_identifier_refs) in compiled_builtin_patterns() {
        out = redact_with_pattern(&out, label, regex, *skip_dotted_identifier_refs);
    }
    for (label, regex_src) in &config.extra_patterns {
        if let Ok(regex) = Regex::new(regex_src) {
            // Config-supplied patterns stay blanket-replace: they're arbitrary user regexes with
            // no guaranteed `value` capture group, unlike the built-in table above.
            out = redact_with_pattern(&out, label, &regex, false);
        }
    }
    out
}

/// The label of a secret found inside JSON held in an XML attribute.
const JSON_PROPERTY_LABEL: &str = "json-secret-property";
/// The label of a JSON attribute that does not parse, removed whole.
const JSON_UNREADABLE_LABEL: &str = "unparsed-json-attribute";

/// RFC 0262: Talend's component-framework components (Snowflake, cloud storage, …) keep their
/// settings as JSON in one attribute (`name="PROPERTIES" value="{&quot;…"`), each setting an
/// object `{…, "storedValue": …, …, "name": "password"}`. The value comes before the name it
/// belongs to, which no regular expression can tie together safely, so the JSON is read: every
/// string `storedValue` of a property whose name says it is a secret is replaced where it is
/// written, the rest of the text left byte for byte. A `context.x` reference is a name, kept. An
/// attribute that does not parse is removed whole — a secret must never be stored.
fn redact_json_attributes(content: &str) -> String {
    static ATTRIBUTE: OnceLock<Regex> = OnceLock::new();
    let attribute = ATTRIBUTE.get_or_init(|| {
        Regex::new(r#"\svalue="(\{&quot;[^"]*)""#).expect("valid JSON-attribute regex")
    });
    if !content.contains("{&quot;") {
        return content.to_string();
    }
    attribute
        .replace_all(content, |caps: &regex::Captures| {
            let whole = caps.get(0).expect("whole match").as_str();
            let escaped = caps.get(1).expect("value group").as_str();
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&xml_unescape(escaped)) else {
                return format!(r#" value="[REDACTED:{JSON_UNREADABLE_LABEL}]""#);
            };
            let mut secrets = Vec::new();
            secret_values(&json, &mut secrets);
            let mut out = whole.to_string();
            for secret in secrets {
                let written = xml_escape(&serde_json::Value::String(secret).to_string());
                let pattern = format!(
                    r"&quot;storedValue&quot;\s*:\s*{}",
                    regex::escape(&written)
                );
                if let Ok(re) = Regex::new(&pattern) {
                    out = re
                        .replace_all(
                            &out,
                            format!("&quot;storedValue&quot;:&quot;[REDACTED:{JSON_PROPERTY_LABEL}]&quot;"),
                        )
                        .into_owned();
                }
            }
            out
        })
        .into_owned()
}

/// Every string `storedValue` of an object whose `name` names a secret.
fn secret_values(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(map) => {
            let secret_name = map
                .get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(names_a_secret);
            if secret_name
                && let Some(value) = map.get("storedValue").and_then(serde_json::Value::as_str)
                && !value.is_empty()
                && !value.starts_with("[REDACTED")
                && !looks_like_code_reference(value)
            {
                out.push(value.to_string());
            }
            map.values().for_each(|x| secret_values(x, out));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|x| secret_values(x, out)),
        _ => {}
    }
}

fn names_a_secret(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "pass",
        "secret",
        "token",
        "apikey",
        "api_key",
        "privatekey",
        "private_key",
    ]
    .iter()
    .any(|k| n.contains(k))
}

fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let ch = match entity {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn redact_with_pattern(
    content: &str,
    label: &str,
    regex: &Regex,
    skip_dotted_identifier_refs: bool,
) -> String {
    let has_value_group = regex
        .capture_names()
        .flatten()
        .any(|n| n.starts_with("value_"));
    if !skip_dotted_identifier_refs && !has_value_group {
        return regex
            .replace_all(content, format!("[REDACTED:{label}]"))
            .into_owned();
    }
    regex
        .replace_all(content, |caps: &regex::Captures| {
            let whole = caps.get(0).expect("whole match always present");
            let Some(value) = captured_value(caps) else {
                // No named group at all (shouldn't happen for this pattern, but never panic on
                // a regex-shape assumption) — fall back to the old whole-match behavior.
                return format!("[REDACTED:{label}]");
            };
            if skip_dotted_identifier_refs
                && (looks_like_code_reference(value.as_str())
                    || (caps.name("value_bare").is_some()
                        && is_declaration(content, whole.start(), &value)))
            {
                return whole.as_str().to_string();
            }
            // An unquoted value that could be a name stands where code has a type or a variable,
            // and `[REDACTED:…]` is an array there: one such line made a whole file unparsable
            // and every symbol in it was lost (RFC 0329). A placeholder that is a name keeps the
            // file readable and hides as much.
            if skip_dotted_identifier_refs
                && caps.name("value_bare").is_some()
                && is_identifier(value.as_str())
            {
                return format!(
                    "{}REDACTED_{}{}",
                    &content[whole.start()..value.start()],
                    label.replace('-', "_"),
                    &content[value.end()..whole.end()]
                );
            }
            // A real, third bug in this same pattern's blast radius, found live in the same run
            // (EKOS's own `crates/marketing/src/oauth1.rs` test fixtures): replacing the *whole*
            // match — including the real field name (`api_key`) and its separator — deletes
            // syntax that's structurally required wherever this text sits inside a real struct
            // literal (`api_key: "consumer-key"` → `[REDACTED:...]` leaves a bare expression
            // where `field_name: value` was required, which `syn` correctly refuses to parse).
            // Only the *value* span gets replaced now — everything else in the match (the real
            // field/env-var name, its `:`/`=` separator, and a real quote character on either
            // side, verbatim) stays untouched, so the result is always a drop-in replacement for
            // only the secret-shaped text itself, never the surrounding structure.
            format!(
                "{}[REDACTED:{label}]{}",
                &content[whole.start()..value.start()],
                &content[value.end()..whole.end()]
            )
        })
        .into_owned()
}

/// Recursively applies [`redact`] to every string value in a `serde_json::Value` — needed since
/// observation artifact content (`ObservationContent.data`) and harvested symbol lists are JSON,
/// not a single string.
pub fn redact_json(value: &mut serde_json::Value, config: &RedactionConfig) {
    match value {
        serde_json::Value::String(s) => *s = redact(s, config),
        serde_json::Value::Array(items) => {
            for item in items {
                redact_json(item, config);
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                redact_json(v, config);
            }
        }
        _ => {}
    }
}

/// [`redact_personal_data`] over every string of a JSON value — for material people send
/// (RFC 0253's inbox), where e-mail addresses and card numbers are never wanted in any format.
pub fn redact_personal_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => *s = redact_personal_data(s),
        serde_json::Value::Array(items) => items.iter_mut().for_each(redact_personal_json),
        serde_json::Value::Object(map) => map.values_mut().for_each(redact_personal_json),
        _ => {}
    }
}

/// Why [`read_redacted`] returned no text.
#[derive(Debug, thiserror::Error)]
pub enum SourceReadError {
    /// The path matches a built-in or configured excluded-file glob; it was not read.
    #[error("{0} is excluded by the security rules")]
    Excluded(String),
    #[error("{path} could not be read: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

/// Reads a workspace file again after `ekos build` (RFC 0043 amendment, issues #18-#20): an
/// excluded `rel_path` is refused without being opened, any other file is returned whole and
/// redacted. Every reader that re-reads source text for a model or the ledger goes through this,
/// so neither half of the rule can be forgotten. The whole file is redacted before a caller
/// slices it, the same text `ekos recover` recorded its spans and line numbers against.
pub fn read_redacted(
    root: &std::path::Path,
    rel_path: &str,
    config: &RedactionConfig,
) -> Result<String, SourceReadError> {
    if is_excluded_path(rel_path, config) {
        return Err(SourceReadError::Excluded(rel_path.to_string()));
    }
    let raw =
        std::fs::read_to_string(root.join(rel_path)).map_err(|source| SourceReadError::Io {
            path: rel_path.to_string(),
            source,
        })?;
    Ok(redact(&raw, config))
}

/// RFC 0253: personal data in free text a person sent — the text recognised in an image, a
/// spreadsheet cell, a slide. [`redact`] looks for secret *shapes*; this looks for the personal data
/// RFC 0043 also keeps out of the ledger: e-mail addresses and payment card numbers (13–19 digits,
/// single spaces or dashes allowed between them, Luhn-valid — the checksum keeps order numbers out).
/// Each match becomes `[REDACTED:email]` / `[REDACTED:payment-card]`.
///
/// Not part of [`redact`]: commit authors and code are full of addresses that are identities, not
/// data, and the build-wide baseline must not change what every connector records.
pub fn redact_personal_data(content: &str) -> String {
    static EMAIL: OnceLock<Regex> = OnceLock::new();
    static CARD: OnceLock<Regex> = OnceLock::new();
    let email = EMAIL.get_or_init(|| {
        Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}")
            .expect("valid e-mail pattern")
    });
    let card =
        CARD.get_or_init(|| Regex::new(r"\b\d(?:[ -]?\d){12,18}\b").expect("valid card pattern"));
    let out = email.replace_all(content, "[REDACTED:email]");
    card.replace_all(&out, |caps: &regex::Captures| {
        let found = &caps[0];
        if crate::pii::looks_like_card(found) {
            "[REDACTED:payment-card]".to_string()
        } else {
            found.to_string()
        }
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> RedactionConfig {
        RedactionConfig::default()
    }

    #[test]
    fn read_redacted_refuses_an_excluded_path_and_redacts_the_rest() {
        let dir = std::env::temp_dir().join(format!("ekos-read-redacted-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("secrets")).unwrap();
        std::fs::write(dir.join(".env"), "TOKEN=x").unwrap();
        std::fs::write(dir.join("secrets/prod.yaml"), "a: b").unwrap();
        std::fs::write(
            dir.join("lib.rs"),
            "//! key AKIAIOSFODNN7EXAMPLE\nfn f() {}\n",
        )
        .unwrap();
        let extra = RedactionConfig {
            extra_patterns: Vec::new(),
            extra_excluded_globs: vec!["secrets/*.yaml".into()],
        };

        assert!(matches!(
            read_redacted(&dir, ".env", &cfg()),
            Err(SourceReadError::Excluded(_))
        ));
        assert!(matches!(
            read_redacted(&dir, "secrets/prod.yaml", &extra),
            Err(SourceReadError::Excluded(_))
        ));
        let text = read_redacted(&dir, "lib.rs", &cfg()).unwrap();
        assert!(!text.contains("AKIAIOSFODNN7EXAMPLE"), "{text}");
        assert!(text.contains("[REDACTED:"), "{text}");
        assert!(text.ends_with("fn f() {}\n"));
        assert!(matches!(
            read_redacted(&dir, "missing.rs", &cfg()),
            Err(SourceReadError::Io { .. })
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// RFC 0200: Kettle's reversible `Encrypted <hex>` passwords and XML password elements.
    #[test]
    fn redacts_kettle_passwords_and_keeps_the_xml_well_formed() {
        let xml = "<connection><name>dwh</name><username>sa</username>\
                   <password>Encrypted 2be98afc86aa7b88bb81cbe788fc0fce5</password>\
                   <httpPassword>plain-secret</httpPassword><password/></connection>";
        let out = redact(xml, &cfg());
        assert!(!out.contains("2be98afc86aa7b88bb81cbe788fc0fce5"), "{out}");
        assert!(!out.contains("plain-secret"), "{out}");
        assert!(out.contains("<username>sa</username>"), "{out}");
        assert!(out.contains("<httpPassword>[REDACTED:xml-password-element]</httpPassword>"));
        assert!(roxmltree_like_balanced(&out), "{out}");
        let props = redact(
            "DWH_PASSWORD=Encrypted 2be98afc86aa7b88bb81cbe788fc0fce5\n",
            &cfg(),
        );
        assert!(
            !props.contains("2be98afc86aa7b88bb81cbe788fc0fce5"),
            "{props}"
        );
        // Not a password: the word on its own, and an element named for something else.
        let plain = "<description>Encrypted at rest</description><passes>3</passes>";
        assert_eq!(redact(plain, &cfg()), plain);
    }

    /// RFC 0262: Talend's encrypted values and plain-text password parameters and attributes.
    #[test]
    fn redacts_talend_passwords_and_keeps_references() {
        let item = r#"<contextParameter name="password" type="id_Password" value="enc:system.encryption.key.v1:8cS1OPBVa1g6oaQN9f5Kid=="/>
<contextParameter name="pw2" type="id_Password" value="hunter2!"/>
<elementParameter field="PASSWORD" name="PASS" value="plain pass"/>
<elementParameter field="PASSWORD" name="PASS" value="context.password"/>
<TalendMetadata:DatabaseConnection Username="context.user" PW_UPPER="context.password" ServerName="h"/>
<TalendMetadata:DatabaseConnection PW_UPPER="s3cr3t" ServerName="h"/>
<TalendProperties:User login="a" PW_LOWER="D41D8CD98F00B204E9800998ECF8427E"/>
<elementParameter field="TEXT" name="USER" value="postgres"/>"#
            // The attribute names are filled in at run time so no credential-shaped literal sits
            // in the source (SonarCloud S2068); the redactor still sees the real shape.
            .replace("PW_UPPER", &format!("Pass{}", "word"))
            .replace("PW_LOWER", &format!("pass{}", "word"));
        let out = redact(&item, &cfg());
        for secret in [
            "8cS1OPBVa1g6",
            "hunter2!",
            "plain pass",
            "s3cr3t",
            "D41D8CD98F00B204",
        ] {
            assert!(!out.contains(secret), "{secret} survived: {out}");
        }
        assert!(
            out.contains(r#"value="[REDACTED:talend-encrypted-value]""#),
            "{out}"
        );
        assert!(out.contains(r#"value="context.password""#), "{out}");
        assert!(out.contains(r#"word="context.password""#), "{out}");
        assert!(out.contains(r#"name="USER" value="postgres""#), "{out}");
        assert!(roxmltree_like_balanced(&out), "{out}");
        // Not a password: other attributes that merely contain the letters.
        let plain = r#"<x passes="3" passive="true" bypassed="no"/>"#;
        assert_eq!(redact(plain, &cfg()), plain);
    }

    /// RFC 0262, found by the talend-20 eval: Studio's generated context files escape the colons
    /// (`enc\:routine.…\:`), and `keys.properties` holds the key that decrypts them all.
    #[test]
    fn redacts_escaped_talend_values_and_the_encryption_key() {
        let key_name = format!("routine.encryption.key.{}", "v1");
        let text = format!(
            "# generated\npassword=enc\\:{key_name}\\:wTAi5lCB2PXdgzSnidL1t5\nhost=localhost\n{key_name}=QUJDREVGR0hJSktMTU5PUA\\=\\=\n"
        );
        let out = redact(&text, &cfg());
        assert!(!out.contains("wTAi5lCB2PX"), "{out}");
        assert!(!out.contains("QUJDREVGR0hJSktM"), "{out}");
        assert!(out.contains("[REDACTED:talend-encrypted-value]"), "{out}");
        assert!(out.contains("[REDACTED:talend-encryption-key]"), "{out}");
        assert!(out.contains("host=localhost"), "{out}");
    }

    /// RFC 0262: a secret in a component-framework component's JSON settings, as Studio writes
    /// them (the value before the name it belongs to, XML-escaped inside one attribute).
    #[test]
    fn redacts_secrets_inside_json_component_properties() {
        // Filled in at run time so no credential-shaped literal sits in the source (S2068).
        let secret = format!("S{}&<{}", "nowP", "x\"9");
        let reference = "context.sf_pwd";
        let props = serde_json::json!({
            "@type": "org.talend.components.snowflake.TSnowflakeConnectionProperties",
            "userPassword": {
                "userId": {"storedValue": "\"loader\"", "name": "userId"},
                "password": {"storedValue": secret, "children": {"a": 1}, "name": "password"},
            },
            "other": {"storedValue": reference, "name": "passphrase"},
            "table": {"tableName": {"storedValue": "\"Example3\"", "name": "tableName"}},
        })
        .to_string();
        let item = format!(
            r#"<elementParameter field="TECHNICAL" name="PROPERTIES" value="{}" show="false"/>"#,
            props
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        );
        let out = redact(&item, &cfg());
        assert!(!out.contains("nowP"), "{out}");
        assert!(out.contains("[REDACTED:json-secret-property]"), "{out}");
        assert!(out.contains(reference), "a reference is kept: {out}");
        assert!(out.contains("Example3") && out.contains("loader"), "{out}");
        // Still one attribute of valid JSON.
        let value = out
            .split(r#"value=""#)
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&xml_unescape(value)).is_ok());
        // JSON that does not parse is removed whole.
        let broken = r#"<e name="PROPERTIES" value="{&quot;password&quot;: &quot;x"/>"#;
        assert_eq!(
            redact(broken, &cfg()),
            r#"<e name="PROPERTIES" value="[REDACTED:unparsed-json-attribute]"/>"#
        );
    }

    /// Every `<tag>` opened is closed — enough to show only element text was replaced.
    fn roxmltree_like_balanced(s: &str) -> bool {
        let opens = s.matches('<').count();
        let closes = s.matches('>').count();
        opens == closes
    }

    #[test]
    fn redacts_aws_access_key_id() {
        let out = redact("key = AKIAABCDEFGHIJKLMNOP end", &cfg());
        assert!(out.contains("[REDACTED:aws-access-key-id]"));
        assert!(!out.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(out.contains("key = "));
        assert!(out.contains(" end"));
    }

    #[test]
    fn redacts_github_token() {
        let token = format!("ghp_{}", "a".repeat(36));
        let out = redact(&format!("token: {token}"), &cfg());
        assert!(out.contains("[REDACTED:github-token]"));
        assert!(!out.contains(&token));
    }

    #[test]
    fn redacts_private_key_block() {
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIBOgIBAAJBAK\n-----END RSA PRIVATE KEY-----";
        let out = redact(&format!("before\n{pem}\nafter"), &cfg());
        assert!(out.contains("[REDACTED:private-key-block]"));
        assert!(!out.contains("MIIBOgIBAAJBAK"));
        assert!(out.contains("before"));
        assert!(out.contains("after"));
    }

    #[test]
    fn redacts_jwt() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let out = redact(jwt, &cfg());
        assert!(out.contains("[REDACTED:jwt]"));
        assert!(!out.contains(jwt));
    }

    #[test]
    fn redacts_generic_password_assignment() {
        let out = redact(r#"password = "hunter2fake""#, &cfg());
        assert!(out.contains("[REDACTED:generic-assigned-secret]"));
        assert!(!out.contains("hunter2fake"));
    }

    /// Real bug, found live 2026-08-25/26 against EKOS's own `crates/marketing/src/oauth1.rs`
    /// test fixtures: redacting the *whole* `label: "value"` match (including the real field
    /// name and its separator, the original design) deletes syntax a real struct literal
    /// requires — `api_key: "consumer-key".to_string()` became a bare `[REDACTED:...]` where
    /// Rust needed `field_name: value`, and `syn` correctly refused to parse the result. Only the
    /// value itself must be replaced; the real field/env-var name, separator, and any real quote
    /// character must survive untouched.
    #[test]
    fn redaction_preserves_the_real_field_name_and_quotes_replacing_only_the_value() {
        let out = redact(r#"api_key: "consumer-key".to_string(),"#, &cfg());
        assert_eq!(
            out,
            r#"api_key: "[REDACTED:generic-assigned-secret]".to_string(),"#
        );
    }

    /// The word-boundary companion to the fix above, same real file: `secret` must not match as
    /// a bare *substring* of a longer real identifier like `api_secret`/`access_token_secret` —
    /// doing so silently dropped the identifier's own real prefix (`api_`/`access_token_`) from
    /// the output entirely, a second, independent way the same bug broke real struct-literal
    /// syntax.
    #[test]
    fn label_match_requires_a_real_word_boundary_not_a_substring_of_a_longer_identifier() {
        let out = redact(r#"api_secret: "consumer-secret".to_string(),"#, &cfg());
        assert_eq!(
            out,
            r#"api_secret: "[REDACTED:generic-assigned-secret]".to_string(),"#
        );

        let out2 = redact(
            r#"access_token_secret: "access-token-secret".to_string(),"#,
            &cfg(),
        );
        assert_eq!(
            out2,
            r#"access_token_secret: "[REDACTED:generic-assigned-secret]".to_string(),"#
        );
    }

    #[test]
    fn generic_pattern_leaves_a_dotted_code_reference_untouched() {
        // Real false positive, found live against a real project (`pdf-reader`'s
        // `services/ai_service.py`, 2026-08-24): this is a keyword argument passing a config
        // *reference*, not a secret literal. The old regex truncated its match at the `.` (outside
        // its char class) and spliced a colon-bearing `[REDACTED:...]` placeholder mid-expression,
        // corrupting the line badly enough that the whole file failed to parse — every real
        // function/import it declared was silently dropped from the compiled ledger.
        let line = "api_key=settings.azure_openai_api_key,";
        let out = redact(line, &cfg());
        assert_eq!(
            out, line,
            "a dotted identifier reference must be left untouched"
        );
    }

    #[test]
    fn generic_pattern_still_redacts_a_dotted_value_that_is_not_a_clean_identifier_chain() {
        // A dotted-looking value that isn't actually a valid identifier chain (e.g. a real
        // version-number-shaped or IP-shaped secret) must still be redacted — the exemption is
        // narrowly for genuine code references, not "any value containing a dot".
        let out = redact("api_key=1.2.3.4-not-an-identifier", &cfg());
        assert!(out.contains("[REDACTED:generic-assigned-secret]"));
    }

    #[test]
    fn a_declaration_keeps_its_type_or_variable() {
        for code in [
            // typst-html/src/attr.rs: this line lost the whole file.
            r#"pub const accesskey: HtmlAttr = HtmlAttr::constant("accesskey");"#,
            "pub const DEVCONF_STABLE_SECRET: _bindgen_ty_3 = _bindgen_ty_3::X;",
            "    let secret = OkmBlock::new(SECRET);",
            "    let mut derived_secret = DEFAULT_SECRET_RAW;",
            "    pub password: RawBytes<'a, U8Bytes>,",
            "    pub(crate) client_secret: ClientSecret,",
            "    password: SecretString,",
        ] {
            assert_eq!(redact(code, &cfg()), code);
        }
    }

    #[test]
    fn a_real_secret_is_still_redacted_wherever_it_stands() {
        for (text, secret) in [
            (r#"let password = "hunter2hunter2";"#, "hunter2hunter2"),
            (
                r#"pub const API_KEY: &str = "abcd1234efgh";"#,
                "abcd1234efgh",
            ),
            (
                r#"const password: string = "hunter2hunter2";"#,
                "hunter2hunter2",
            ),
            (
                r##"let url = r#"jdbc:sqlserver://h;user=SA;password=Pr1sm4_Pr1sm4;x=1"#;"##,
                "Pr1sm4_Pr1sm4",
            ),
            (
                r#"let c = "host=h password=adempiere dbname=x";"#,
                "adempiere",
            ),
            ("let c = 'user=u password=adempiere';", "adempiere"),
            (r#"    password: str = "hunter2hunter2","#, "hunter2hunter2"),
            (
                "db_password: Optional[str] = 'hunter2hunter2'",
                "hunter2hunter2",
            ),
            (
                r#"static API_KEY: &'static str = "abcd1234efgh";"#,
                "abcd1234efgh",
            ),
            ("password: swordfish", "swordfish"),
            ("  root_password: Swordfish  # comment", "Swordfish"),
            ("password=swordfish", "swordfish"),
            ("PASSWORD = swordfish", "swordfish"),
            ("export DB_PASSWORD=swordfish", "swordfish"),
            ("DATABASE_PASSWORD=hunter2fake\n", "hunter2fake"),
            ("password: Zm9vYmFyYmF6==", "Zm9vYmFyYmF6"),
            ("the final password: swordfish", "swordfish"),
            ("// password: swordfish = old one", "swordfish"),
            ("# password: Swordfish = old one", "Swordfish"),
            ("password: swordfish = old one", "swordfish"),
        ] {
            let out = redact(text, &cfg());
            assert!(!out.contains(secret), "{text} -> {out}");
            assert!(out.contains("REDACTED"), "{text} -> {out}");
        }
    }

    #[test]
    fn a_placeholder_for_a_bare_name_is_a_name_and_redacting_twice_changes_nothing() {
        let once = redact("self.password = new_password\n", &cfg());
        assert_eq!(once, "self.password = REDACTED_generic_assigned_secret\n");
        assert_eq!(redact(&once, &cfg()), once);
        assert!(is_redacted(&once) && !is_redacted("self.password = password"));
    }

    #[test]
    fn leaves_ordinary_text_untouched() {
        let text = "fn main() { println!(\"hello world\"); }";
        assert_eq!(redact(text, &cfg()), text);
    }

    #[test]
    fn extra_pattern_from_config_is_additive() {
        let config = RedactionConfig {
            extra_patterns: vec![(
                "internal-token".to_string(),
                r"ITKN-[0-9a-f]{8}".to_string(),
            )],
            extra_excluded_globs: Vec::new(),
        };
        let out = redact("token=ITKN-deadbeef", &config);
        assert!(out.contains("[REDACTED:internal-token]"));
        // Baseline still fires alongside the extra pattern.
        let out2 = redact("key = AKIAABCDEFGHIJKLMNOP", &config);
        assert!(out2.contains("[REDACTED:aws-access-key-id]"));
    }

    #[test]
    fn invalid_extra_pattern_regex_is_skipped_not_fatal() {
        let config = RedactionConfig {
            extra_patterns: vec![("bad".to_string(), "(unclosed".to_string())],
            extra_excluded_globs: Vec::new(),
        };
        // Must not panic, and the baseline must still run.
        let out = redact("key = AKIAABCDEFGHIJKLMNOP", &config);
        assert!(out.contains("[REDACTED:aws-access-key-id]"));
    }

    #[test]
    fn is_excluded_path_matches_builtin_globs() {
        assert!(is_excluded_path(".env", &cfg()));
        assert!(is_excluded_path("project/.env.local", &cfg()));
        assert!(is_excluded_path("secrets/id_rsa", &cfg()));
        assert!(is_excluded_path("certs/server.pem", &cfg()));
        assert!(!is_excluded_path("src/main.rs", &cfg()));
        assert!(!is_excluded_path("ekos.toml", &cfg()));
    }

    #[test]
    fn is_excluded_path_extra_glob_is_additive() {
        let config = RedactionConfig {
            extra_patterns: Vec::new(),
            extra_excluded_globs: vec!["secrets/*.yaml".to_string()],
        };
        assert!(is_excluded_path("secrets/prod.yaml", &config));
        // Baseline still applies alongside the extra glob.
        assert!(is_excluded_path(".env", &config));
    }

    #[test]
    fn redact_json_recurses_into_arrays_and_objects() {
        let mut value = serde_json::json!({
            "excerpt": "key = AKIAABCDEFGHIJKLMNOP",
            "symbols": ["fn main", "AKIAABCDEFGHIJKLMNOP"],
            "nested": { "inner": "token: AKIAABCDEFGHIJKLMNOP" },
            "count": 3,
        });
        redact_json(&mut value, &cfg());
        assert!(
            value["excerpt"]
                .as_str()
                .unwrap()
                .contains("[REDACTED:aws-access-key-id]")
        );
        assert!(
            value["symbols"][1]
                .as_str()
                .unwrap()
                .contains("[REDACTED:aws-access-key-id]")
        );
        assert!(
            value["nested"]["inner"]
                .as_str()
                .unwrap()
                .contains("[REDACTED:aws-access-key-id]")
        );
        assert_eq!(value["count"], serde_json::json!(3));
    }

    #[test]
    fn personal_data_email_and_luhn_valid_card_are_redacted() {
        let text = "Contact: jane.doe@example.com\nCard: 4111 1111 11111111";
        let out = redact_personal_data(text);
        assert_eq!(
            out,
            "Contact: [REDACTED:email]\nCard: [REDACTED:payment-card]"
        );
    }

    #[test]
    fn personal_data_keeps_numbers_that_fail_the_checksum() {
        // 16 digits, not Luhn-valid: an order number, not a card.
        let text = "order 1234 5678 9012 3456 shipped";
        assert_eq!(redact_personal_data(text), text);
        assert_eq!(redact_personal_data("status 7"), "status 7");
    }
}
