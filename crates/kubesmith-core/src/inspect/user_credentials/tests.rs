use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;

const NOW: UnixTime = UnixTime(1_800_000_000);
const SOON: Duration = Duration::from_secs(300);
const CERTIFICATE: &[u8] = include_bytes!("../../../tests/fixtures/inspect/client-ed25519.pem");
const KEY: &[u8] = include_bytes!("../../../tests/fixtures/inspect/client-ed25519.pkcs8.key");
const OTHER_KEY: &[u8] = include_bytes!("../../../tests/fixtures/inspect/other-ed25519.pkcs8.key");
const EXPIRED: &[u8] = include_bytes!("../../../tests/fixtures/inspect/expired.pem");
const P521_CERTIFICATE: &[u8] = include_bytes!("../../../tests/fixtures/inspect/client-p521.pem");
const P521_KEY: &[u8] = include_bytes!("../../../tests/fixtures/inspect/client-p521.pkcs8.key");
const X25519_KEY: &[u8] = include_bytes!("../../../tests/fixtures/inspect/x25519.pkcs8.key");

fn token(header: &str, payload: &str, signature: &str) -> String {
    format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(header),
        URL_SAFE_NO_PAD.encode(payload),
        URL_SAFE_NO_PAD.encode(signature)
    )
}

#[test]
fn summary_contains_only_explicit_header_and_time_fields() {
    let value = token(
        r#"{"alg":"RS256","typ":"JWT","kid":"fictional-key-id","extra":"hidden-header-value"}"#,
        r#"{"exp":1800000030,"iat":1799999980,"nbf":"not-a-number","sub":"hidden-subject"}"#,
        "fictional-signature",
    );
    let summary = jwt_summary(&value, NOW, SOON).unwrap();
    assert_eq!(summary.signature, SignatureCheck::NotVerified);
    assert_eq!(
        summary.header.alg.as_ref().map(Secret::expose),
        Some("RS256")
    );
    assert_eq!(summary.header.typ.as_ref().map(Secret::expose), Some("JWT"));
    assert_eq!(
        summary.header.kid.as_ref().map(Secret::expose),
        Some("fictional-key-id")
    );
    assert_eq!(
        summary.expires,
        TimeClaim::At {
            time: UnixTime(1_800_000_030),
            offset_seconds: 30
        }
    );
    assert_eq!(
        summary.issued_at,
        TimeClaim::At {
            time: UnixTime(1_799_999_980),
            offset_seconds: -20
        }
    );
    assert_eq!(summary.not_before, TimeClaim::Unreadable);
    assert_eq!(summary.status, Validity::ExpiresSoon);
    assert_eq!(
        jwt_summary(&value, UnixTime(1_800_001_000), SOON)
            .unwrap()
            .status,
        Validity::Expired
    );
    for output in [format!("{summary:?}"), format!("{:?}", summary.header)] {
        for marker in [
            "fictional-key-id",
            "hidden-subject",
            "hidden-header-value",
            "fictional-signature",
        ] {
            assert!(!output.contains(marker));
        }
    }
}

#[test]
fn decoded_payload_preserves_order_duplicates_and_claim_text_without_debug_leaks() {
    let value = token(
        r#"{"alg":"RS256","typ":"JWT"}"#,
        r#"{"sub":"first-subject","custom-secret-claim":{"value":"private claim body"},"sub":"second-subject","exp":1800000050}"#,
        "fictional-signature",
    );
    let payload = jwt_payload(&value, NOW, SOON).unwrap();
    assert_eq!(payload.signature, SignatureCheck::NotVerified);
    let claims = payload.claims();
    assert_eq!(
        claims.iter().map(JwtClaim::name).collect::<Vec<_>>(),
        ["sub", "custom-secret-claim", "sub", "exp"]
    );
    assert_eq!(claims[0].value(), &json!("first-subject"));
    assert_eq!(claims[1].value(), &json!({"value": "private claim body"}));
    assert_ne!(
        claims[0].text(Language::En).unwrap().title,
        claims[0].text(Language::Ru).unwrap().title
    );
    assert!(claims[1].text(Language::En).is_none());
    assert_eq!(payload.formatted_json().matches("\"sub\":").count(), 2);
    assert!(!payload.formatted_json().contains("fictional-signature"));
    let debug = format!("{payload:?} {claims:?}");
    for marker in [
        "custom-secret-claim",
        "first-subject",
        "second-subject",
        "private claim body",
        "fictional-signature",
    ] {
        assert!(!debug.contains(marker));
    }
}

#[test]
fn jwt_raw_limit_applies_to_both_views_before_trimming() {
    let compact = token(r#"{"alg":"RS256"}"#, "{}", "fictional");
    let at_limit = format!("{compact}{}", " ".repeat(MAX_TOKEN_LEN - compact.len()));
    assert!(jwt_summary(&at_limit, NOW, SOON).is_ok());
    assert!(jwt_payload(&at_limit, NOW, SOON).is_ok());
    let over_limit = format!("{at_limit} ");
    assert_eq!(
        jwt_summary(&over_limit, NOW, SOON),
        Err(JwtError::TooLong {
            length: MAX_TOKEN_LEN + 1
        })
    );
    assert_eq!(
        jwt_payload(&over_limit, NOW, SOON),
        Err(JwtError::TooLong {
            length: MAX_TOKEN_LEN + 1
        })
    );
    assert!(!looks_like_jwt(&over_limit));
}

#[test]
fn large_deep_and_wide_payloads_fit_the_output_bounds() {
    let deep = format!(
        "{{\"deep\":{}{}0{}}}",
        "[".repeat(125),
        "0,".repeat(24_400),
        "]".repeat(125),
    );
    let header = r#"{"alg":"RS256"}"#;
    let raw = token(header, &deep, "sig");
    let report = jwt_payload(&raw, NOW, SOON).unwrap();
    assert!(report.formatted_json().len() > 5 * 1024 * 1024);
    assert!(report.formatted_json().len() <= MAX_JWT_PAYLOAD_JSON_BYTES);

    let wide = format!("{{{}\"\":0}}", "\"\":0,".repeat(9_800));
    let report = jwt_payload(&token(header, &wide, "sig"), NOW, SOON).unwrap();
    assert_eq!(report.claims().len(), 9_801);
    assert!(report.claims().len() <= MAX_JWT_CLAIMS);
}

#[test]
fn malformed_tokens_and_opaque_values_do_not_appear_in_errors() {
    let opaque = "fictional-opaque-token-without-parts";
    assert!(!looks_like_jwt(opaque));
    for raw in [
        opaque.into(),
        token(
            r#"{"alg":"RS256"}"#,
            "malformed-private-payload",
            "fictional-signature",
        ),
        token(r#"{"alg":"RS256"}"#, "[]", "fictional-signature"),
        "one.two.three.four.five".into(),
        format!(
            "{}.#private-payload.fictional-signature",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#)
        ),
    ] {
        let summary = jwt_summary(&raw, NOW, SOON).unwrap_err();
        let payload = jwt_payload(&raw, NOW, SOON).unwrap_err();
        assert_eq!(summary, payload);
        let output = format!("{summary} {summary:?} {payload:?}");
        assert!(!output.contains(&raw));
        assert!(!output.contains("private-payload"));
        assert!(!output.contains("fictional-signature"));
    }
}

#[test]
fn imports_a_matching_pair_from_pem_and_wrapped_base64() {
    let encoded = STANDARD.encode(KEY);
    let wrapped = format!("{}\r\n{}\n", &encoded[..76], &encoded[76..]);
    let certificate = Some(Material::Pem(CERTIFICATE));
    let imported = import_credentials(certificate, Some(Material::Base64(&wrapped))).unwrap();
    assert_eq!(imported.pair, PairStatus::Match);
    assert_eq!(
        imported.key_data.as_ref().map(Secret::expose),
        Some(encoded.as_str())
    );
    assert_eq!(
        decode_data_field(imported.certificate_data.as_ref().unwrap().expose())
            .unwrap()
            .as_slice(),
        CERTIFICATE
    );
    assert!(!format!("{imported:?} {:?}", Material::Base64(&wrapped)).contains(&encoded));
}

#[test]
fn imports_pkcs1_and_sec1_private_keys_and_matches_the_first_certificate() {
    let pairs: &[(&[u8], &[u8])] = &[
        (
            include_bytes!("../../../tests/fixtures/inspect/client-rsa.pem"),
            include_bytes!("../../../tests/fixtures/inspect/client-rsa.pkcs1.key"),
        ),
        (
            include_bytes!("../../../tests/fixtures/inspect/client-p256.pem"),
            include_bytes!("../../../tests/fixtures/inspect/client-p256.sec1-no-public.key"),
        ),
    ];
    for (certificate, key) in pairs {
        let accepted =
            import_credentials(Some(Material::Pem(certificate)), Some(Material::Pem(key))).unwrap();
        assert_eq!(accepted.pair, PairStatus::Match);
    }
}

#[test]
fn inspection_returns_a_chain_summary_without_credential_bytes() {
    let mut chain = CERTIFICATE.to_vec();
    chain.extend_from_slice(EXPIRED);
    let result =
        inspect_credentials(Some(Material::Pem(&chain)), Some(Material::Pem(KEY)), NOW).unwrap();
    assert_eq!(result.pair, PairStatus::Match);
    let certificate = result.certificate.unwrap();
    assert_eq!(certificate.count, 2);
    assert!(certificate.any_expired);
    assert!(certificate.common_name.is_some());
    let debug = format!("{certificate:?}");
    assert!(!debug.contains(certificate.common_name.as_ref().unwrap().expose()));
    assert!(!debug.contains("BEGIN"));
}

#[test]
fn verified_mismatch_refuses_import_but_is_inspectable() {
    let certificate = Some(Material::Pem(CERTIFICATE));
    let key = Some(Material::Pem(OTHER_KEY));
    assert_eq!(
        import_credentials(certificate, key),
        Err(ImportError::PairMismatch)
    );
    assert_eq!(
        inspect_credentials(certificate, key, NOW).unwrap().pair,
        PairStatus::Mismatch
    );
}

#[test]
fn a_supported_container_without_checker_support_reports_unavailable() {
    let certificate = Some(Material::Pem(P521_CERTIFICATE));
    let key = Some(Material::Pem(P521_KEY));
    let expected = PairStatus::Unavailable {
        input: PairInput::Key,
        reason: CannotCheckReason::Unsupported,
    };
    assert_eq!(import_credentials(certificate, key).unwrap().pair, expected);
    assert_eq!(
        inspect_credentials(certificate, key, NOW).unwrap().pair,
        expected
    );
}

#[test]
fn the_two_halves_are_optional_and_paths_are_not_inputs() {
    let certificate = Some(Material::Pem(CERTIFICATE));
    assert_eq!(
        import_credentials(certificate, None).unwrap().pair,
        PairStatus::Incomplete
    );
    assert_eq!(
        inspect_credentials(certificate, None, NOW).unwrap().pair,
        PairStatus::Incomplete
    );
    assert_eq!(
        inspect_credentials(None, Some(Material::Pem(KEY)), NOW).unwrap(),
        CredentialInspection {
            certificate: None,
            pair: PairStatus::Incomplete,
        }
    );
    let text_path = Material::Pem(b"/fictional/client-path.pem");
    assert_eq!(
        import_credentials(Some(text_path), None),
        Err(ImportError::Certificate)
    );
}

#[test]
fn refuses_non_tls_pkcs8_algorithms() {
    assert_eq!(
        import_credentials(None, Some(Material::Pem(X25519_KEY))),
        Err(ImportError::Key(CannotCheckReason::Unsupported))
    );
}

#[test]
fn refuses_commentary_mixed_blocks_encrypted_keys_and_bad_encoding() {
    let mut mixed = CERTIFICATE.to_vec();
    mixed.extend_from_slice(KEY);
    for certificate in [
        mixed.clone(),
        [CERTIFICATE, b"ignored text"].concat(),
        [
            CERTIFICATE,
            b"-----BEGIN CERTIFICATE-----\nbm90LWNlcnQ=\n-----END CERTIFICATE-----\n",
        ]
        .concat(),
    ] {
        assert_eq!(
            import_credentials(Some(Material::Pem(&certificate)), None),
            Err(ImportError::Certificate)
        );
    }

    for key in [
        mixed,
        [KEY, OTHER_KEY].concat(),
        [KEY, b"trailing text"].concat(),
        [b"leading text\n".as_slice(), KEY].concat(),
    ] {
        assert_eq!(
            import_credentials(None, Some(Material::Pem(&key))),
            Err(ImportError::Key(CannotCheckReason::Unreadable))
        );
    }
    for key in [
        include_bytes!("../../../tests/fixtures/inspect/encrypted.legacy.key").as_slice(),
        include_bytes!("../../../tests/fixtures/inspect/encrypted.pkcs8.key").as_slice(),
    ] {
        assert_eq!(
            import_credentials(None, Some(Material::Pem(key))),
            Err(ImportError::Key(CannotCheckReason::Encrypted))
        );
    }
    assert_eq!(
        import_credentials(None, Some(Material::Base64("not!?base64"))),
        Err(ImportError::Key(CannotCheckReason::Unreadable))
    );
}

#[test]
fn checks_combined_size_and_base64_padding_at_the_boundary() {
    let mut key = KEY.to_vec();
    key.resize(MAX_MATERIAL_BYTES - CERTIFICATE.len(), b'\n');
    let encoded = STANDARD.encode(&key);
    let certificate = Some(Material::Pem(CERTIFICATE));
    assert_eq!(
        import_credentials(certificate, Some(Material::Base64(&encoded)))
            .unwrap()
            .pair,
        PairStatus::Match
    );
    key.push(b'\n');
    assert_eq!(
        import_credentials(certificate, Some(Material::Base64(&STANDARD.encode(&key)))),
        Err(ImportError::TooLarge)
    );
    let excessive_input = "\n".repeat(MAX_ENCODED_INPUT_BYTES + 1);
    assert_eq!(
        import_credentials(certificate, Some(Material::Base64(&excessive_input))),
        Err(ImportError::TooLarge)
    );
}
