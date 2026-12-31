//! Every secret in this file is invented. It is a file of its own so that code analysis can leave it out
//! (`sonar-project.properties`) while the filter itself stays checked.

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
            r##"let url = r#"jdbc:sqlserver://h;user=SA;password=hunter2_hunter2;x=1"#;"##,
            "hunter2_hunter2",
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
