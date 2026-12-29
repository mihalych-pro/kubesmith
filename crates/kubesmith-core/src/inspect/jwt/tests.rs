use ::base64::Engine as _;
use ::base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use serde_json::json;

use super::*;

/// The passed time of most tests.
const NOW: UnixTime = UnixTime(1_800_000_000);
const WINDOW: Duration = Duration::from_secs(900);

/// Build a token from the JSON text of the header and the payload and the signature bytes.
fn token(header: &str, payload: &str, signature: &[u8]) -> String {
    format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(header),
        URL_SAFE_NO_PAD.encode(payload),
        URL_SAFE_NO_PAD.encode(signature)
    )
}

/// Build a token with an RS256 header and a fictional signature.
fn signed(payload: &str) -> String {
    token(
        r#"{"alg":"RS256","kid":"fictional-key-1"}"#,
        payload,
        b"fictional-signature-bytes",
    )
}

fn names(inspection: &TokenInspection) -> Vec<&str> {
    inspection
        .claims
        .iter()
        .map(|claim| claim.name.as_str())
        .collect()
}

fn at(seconds: i64) -> TimeClaim {
    TimeClaim::At {
        time: UnixTime(seconds),
        offset_seconds: seconds - NOW.0,
    }
}

/// A fictional bound service account token: valid from `NOW - 600` to `NOW + 3000`.
fn bound_service_account_token() -> String {
    signed(&format!(
        r#"{{"aud":["https://kubernetes.default.svc.cluster.local"],"exp":{exp},"iat":{start},"iss":"https://kubernetes.default.svc.cluster.local","jti":"0b4c1f8e-fictional","kubernetes.io":{{"namespace":"team-a","node":{{"name":"node-1","uid":"11111111-fictional"}},"pod":{{"name":"web-0","uid":"22222222-fictional"}},"serviceaccount":{{"name":"builder","uid":"33333333-fictional"}},"warnafter":{warn}}},"nbf":{start},"sub":"system:serviceaccount:team-a:builder"}}"#,
        exp = NOW.0 + 3000,
        start = NOW.0 - 600,
        warn = NOW.0 + 1000,
    ))
}

#[test]
fn a_bound_service_account_token_decodes_with_header_claims_and_times() {
    let result = inspect(&bound_service_account_token(), NOW, WINDOW).unwrap();
    assert_eq!(result.signature, SignatureCheck::NotVerified);
    assert_eq!(
        result.header,
        TokenHeader {
            alg: Some("RS256".to_owned()),
            typ: None,
            kid: Some("fictional-key-1".to_owned()),
        }
    );
    assert_eq!(
        names(&result),
        [
            "aud",
            "exp",
            "iat",
            "iss",
            "jti",
            "kubernetes.io",
            "nbf",
            "sub"
        ]
    );
    assert_eq!(
        result.claims[7].value,
        json!("system:serviceaccount:team-a:builder")
    );
    assert_eq!(
        result.claims[5].value["serviceaccount"]["name"],
        json!("builder")
    );
    assert_eq!(result.expires, at(NOW.0 + 3000));
    assert_eq!(result.issued_at, at(NOW.0 - 600));
    assert_eq!(result.not_before, at(NOW.0 - 600));
    assert_eq!(result.status, Validity::Valid);
}

#[test]
fn the_status_follows_the_passed_time() {
    let token = bound_service_account_token();
    let status = |now: i64| inspect(&token, UnixTime(now), WINDOW).unwrap().status;
    assert_eq!(status(NOW.0 - 601), Validity::NotYetValid);
    assert_eq!(status(NOW.0 - 600), Validity::Valid);
    assert_eq!(status(NOW.0 + 2099), Validity::Valid);
    assert_eq!(status(NOW.0 + 2100), Validity::ExpiresSoon);
    assert_eq!(status(NOW.0 + 3000), Validity::ExpiresSoon);
    assert_eq!(status(NOW.0 + 3001), Validity::Expired);
}

#[test]
fn an_openid_connect_token_lists_known_and_unknown_claims() {
    let payload = format!(
        r#"{{"iss":"https://idp.example.test","sub":"fictional-user-42","aud":"kubesmith-test","exp":{exp},"iat":{iat},"auth_time":{iat},"azp":"kubesmith-test","nonce":"n-0S6_WzA2Mj","name":"Jane Example","preferred_username":"jane","email":"jane@example.test","email_verified":true,"groups":["dev","ops"],"x-team":"blue"}}"#,
        exp = NOW.0 + 600,
        iat = NOW.0 - 60,
    );
    let token = token(r#"{"alg":"ES256","typ":"JWT"}"#, &payload, b"sig");
    let result = inspect(&token, NOW, WINDOW).unwrap();
    assert_eq!(result.header.typ.as_deref(), Some("JWT"));
    assert_eq!(result.status, Validity::ExpiresSoon);
    assert_eq!(result.not_before, TimeClaim::Absent);
    let team = result.claims.last().unwrap();
    assert_eq!(team.name, "x-team");
    assert_eq!(team.value, json!("blue"));
    assert_eq!(team.text(Language::En), None);
    let groups = &result.claims[12];
    assert_eq!(groups.value, json!(["dev", "ops"]));
    assert!(groups.text(Language::Zh).is_some());
}

#[test]
fn claims_keep_the_order_of_the_token() {
    let result = inspect(&signed(r#"{"sub":"a","iss":"b"}"#), NOW, WINDOW).unwrap();
    assert_eq!(names(&result), ["sub", "iss"]);
}

#[test]
fn the_formatted_payload_keeps_the_top_level_order() {
    let result = inspect(
        &signed(r#"{"sub":"a","iss":"b","x":{"z":1,"y":2}}"#),
        NOW,
        WINDOW,
    )
    .unwrap();
    assert_eq!(
        result.payload_json,
        "{\n  \"sub\": \"a\",\n  \"iss\": \"b\",\n  \"x\": {\n    \"y\": 2,\n    \"z\": 1\n  }\n}"
    );
}

#[test]
fn an_expired_token_reports_the_distance_to_the_passed_time() {
    let result = inspect(
        &signed(r#"{"exp":1800000000}"#),
        UnixTime(1_800_003_600),
        WINDOW,
    )
    .unwrap();
    assert_eq!(
        result.expires,
        TimeClaim::At {
            time: UnixTime(1_800_000_000),
            offset_seconds: -3600,
        }
    );
    assert_eq!(result.status, Validity::Expired);
}

#[test]
fn a_token_without_exp_has_no_expiry() {
    let result = inspect(&signed(r#"{"sub":"a","iat":1700000000}"#), NOW, WINDOW).unwrap();
    assert_eq!(result.expires, TimeClaim::Absent);
    assert_eq!(result.status, Validity::NoExpiry);
}

#[test]
fn a_text_in_a_time_claim_is_not_readable() {
    let result = inspect(&signed(r#"{"exp":"tomorrow","nbf":null}"#), NOW, WINDOW).unwrap();
    assert_eq!(result.expires, TimeClaim::Unreadable);
    assert_eq!(result.not_before, TimeClaim::Unreadable);
    assert_eq!(result.status, Validity::NoExpiry);
    assert_eq!(result.claims[0].value, json!("tomorrow"));
}

#[test]
fn a_fractional_time_is_cut_to_whole_seconds() {
    let result = inspect(&signed(r#"{"exp":1800000600.75,"iat":-1.5}"#), NOW, WINDOW).unwrap();
    assert_eq!(result.expires, at(1_800_000_600));
    assert_eq!(result.issued_at.time(), Some(UnixTime(-1)));
}

#[test]
fn a_time_of_two_to_the_62_or_more_is_not_readable() {
    let result = inspect(
        &signed(r#"{"exp":4611686018427387904,"nbf":1e300,"iat":-4611686018427387904}"#),
        NOW,
        WINDOW,
    )
    .unwrap();
    assert_eq!(result.expires, TimeClaim::Unreadable);
    assert_eq!(result.not_before, TimeClaim::Unreadable);
    assert_eq!(result.issued_at, TimeClaim::Unreadable);
}

#[test]
fn a_time_compares_with_two_to_the_62_after_the_float_parse_like_go() {
    // 2^62 - 1 rounds to 2^62 as a 64-bit float. 2^62 - 512 is the next float below 2^62.
    let result = inspect(
        &signed(r#"{"exp":4611686018427387903,"iat":4611686018427387392}"#),
        NOW,
        WINDOW,
    )
    .unwrap();
    assert_eq!(result.expires, TimeClaim::Unreadable);
    assert_eq!(
        result.issued_at.time(),
        Some(UnixTime(4_611_686_018_427_387_392))
    );
}

#[test]
fn a_not_yet_valid_token_reports_it_before_expiry() {
    let payload = format!(r#"{{"nbf":{},"exp":{}}}"#, NOW.0 + 60, NOW.0 + 7200);
    let result = inspect(&signed(&payload), NOW, WINDOW).unwrap();
    assert_eq!(result.status, Validity::NotYetValid);
    assert_eq!(result.not_before, at(NOW.0 + 60));
}

#[test]
fn a_repeated_claim_stays_listed_and_the_last_time_counts() {
    let payload = format!(r#"{{"exp":{},"exp":{}}}"#, NOW.0 - 10, NOW.0 + 7200);
    let result = inspect(&signed(&payload), NOW, WINDOW).unwrap();
    assert_eq!(names(&result), ["exp", "exp"]);
    assert_eq!(result.expires, at(NOW.0 + 7200));
    assert_eq!(result.status, Validity::Valid);
}

#[test]
fn an_unsigned_token_decodes() {
    let token = token(r#"{"alg":"none"}"#, r#"{"sub":"a"}"#, b"");
    assert!(token.ends_with('.'));
    let result = inspect(&token, NOW, WINDOW).unwrap();
    assert_eq!(result.header.alg.as_deref(), Some("none"));
    assert_eq!(result.signature, SignatureCheck::NotVerified);
}

#[test]
fn padded_parts_and_white_space_at_the_ends_are_accepted() {
    let padded = format!(
        "{}.{}.{}",
        URL_SAFE.encode(r#"{"alg":"HS256"}"#),
        URL_SAFE.encode(r#"{"sub":"ab"}"#),
        URL_SAFE.encode(b"s")
    );
    assert!(padded.contains('='));
    let result = inspect(&format!(" {padded}\n"), NOW, WINDOW).unwrap();
    assert_eq!(names(&result), ["sub"]);
}

#[test]
fn a_repeated_header_field_takes_the_last_value() {
    let token = token(
        r#"{"alg":"none","kid":"key-a","alg":"RS256","kid":"key-b"}"#,
        "{}",
        b"s",
    );
    let result = inspect(&token, NOW, WINDOW).unwrap();
    assert_eq!(result.header.alg.as_deref(), Some("RS256"));
    assert_eq!(result.header.kid.as_deref(), Some("key-b"));
}

#[test]
fn a_header_field_that_is_not_a_string_is_none() {
    let token = token(r#"{"alg":"RS256","typ":1,"kid":null}"#, "{}", b"s");
    let result = inspect(&token, NOW, WINDOW).unwrap();
    assert_eq!(result.header.typ, None);
    assert_eq!(result.header.kid, None);
    assert!(result.claims.is_empty());
}

#[test]
fn two_parts_give_the_part_count_error_without_the_input() {
    let error = inspect("abc.def", NOW, WINDOW).unwrap_err();
    assert_eq!(error, JwtError::PartCount { found: 2 });
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("abc") && !text.contains("def"), "{text}");
    }
}

#[test]
fn other_part_counts_give_the_part_count_error() {
    assert_eq!(
        inspect("", NOW, WINDOW).unwrap_err(),
        JwtError::PartCount { found: 1 }
    );
    assert_eq!(
        inspect("a.b.c.d", NOW, WINDOW).unwrap_err(),
        JwtError::PartCount { found: 4 }
    );
}

#[test]
fn five_parts_are_an_encrypted_token() {
    let error = inspect("eyJh.ZW5j.aXY.Y2lw.dGFn", NOW, WINDOW).unwrap_err();
    assert_eq!(error, JwtError::Encrypted);
}

#[test]
fn a_part_that_is_not_base64url_names_the_part_and_offset() {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
    let error = inspect(&format!("{header}.ab+c.sig"), NOW, WINDOW).unwrap_err();
    assert_eq!(
        error,
        JwtError::Base64 {
            part: TokenPart::Payload,
            problem: Base64Error::Character { offset: 2 },
        }
    );
    assert_eq!(
        error.to_string(),
        "the payload of the token does not decode: the base64 text has an invalid character at byte 2"
    );
}

#[test]
fn a_signature_that_is_not_base64url_is_refused() {
    let mut token = signed("{}");
    token.push('!');
    let error = inspect(&token, NOW, WINDOW).unwrap_err();
    assert!(matches!(
        error,
        JwtError::Base64 {
            part: TokenPart::Signature,
            problem: Base64Error::Character { .. },
        }
    ));
}

#[test]
fn a_part_with_a_wrong_length_or_extra_padding_is_refused() {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
    assert_eq!(
        inspect(&format!("{header}.abcde.s"), NOW, WINDOW).unwrap_err(),
        JwtError::Base64 {
            part: TokenPart::Payload,
            problem: Base64Error::Length,
        }
    );
    assert_eq!(
        inspect(&format!("{header}.e30===.s"), NOW, WINDOW).unwrap_err(),
        JwtError::Base64 {
            part: TokenPart::Payload,
            problem: Base64Error::Character { offset: 3 },
        }
    );
}

#[test]
fn a_header_that_is_not_json_is_refused() {
    let error = inspect(&token("not json", "{}", b"s"), NOW, WINDOW).unwrap_err();
    assert_eq!(
        error,
        JwtError::InvalidJson {
            part: TokenPart::Header
        }
    );
}

#[test]
fn a_payload_that_is_not_an_object_is_refused() {
    let token = token(r#"{"alg":"RS256"}"#, "[1,2]", b"s");
    assert_eq!(
        inspect(&token, NOW, WINDOW).unwrap_err(),
        JwtError::NotObject {
            part: TokenPart::Payload
        }
    );
}

#[test]
fn an_empty_payload_is_not_valid_json() {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
    assert_eq!(
        inspect(&format!("{header}..s"), NOW, WINDOW).unwrap_err(),
        JwtError::InvalidJson {
            part: TokenPart::Payload
        }
    );
}

#[test]
fn input_over_the_size_limit_is_refused_before_decoding() {
    let filler = "a".repeat(MAX_TOKEN_LEN);
    let error = inspect(&format!("{filler}.b.c"), NOW, WINDOW).unwrap_err();
    assert_eq!(
        error,
        JwtError::TooLong {
            length: MAX_TOKEN_LEN + 4
        }
    );
}

#[test]
fn input_at_the_size_limit_is_read() {
    let base = signed(r#"{"sub":"a"}"#);
    let padding = " ".repeat(MAX_TOKEN_LEN - base.len());
    let token = format!("{base}{padding}");
    assert_eq!(token.len(), MAX_TOKEN_LEN);
    assert!(inspect(&token, NOW, WINDOW).is_ok());
}

#[test]
fn a_service_account_token_looks_like_a_jwt() {
    assert!(looks_like_jwt(&bound_service_account_token()));
    assert!(looks_like_jwt(&token(r#"{"alg":"none"}"#, "{}", b"")));
}

#[test]
fn an_opaque_token_does_not_look_like_a_jwt() {
    assert!(!looks_like_jwt("fictional0opaque0bearer0token0value"));
    assert!(!looks_like_jwt("abc.def"));
    assert!(!looks_like_jwt("a.b.c"));
}

#[test]
fn a_header_without_a_string_alg_does_not_look_like_a_jwt() {
    assert!(!looks_like_jwt(&token(r#"{"typ":"JWT"}"#, "{}", b"s")));
    assert!(!looks_like_jwt(&token(r#"{"alg":7}"#, "{}", b"s")));
}

#[test]
fn a_bad_payload_or_signature_does_not_look_like_a_jwt() {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
    assert!(!looks_like_jwt(&format!("{header}.a+b.s")));
    assert!(!looks_like_jwt(&format!("{header}.e30.s/")));
}

#[test]
fn debug_of_a_result_shows_names_and_hides_values() {
    let markers = [
        "MARKER-EMAIL-7f3a",
        "MARKER-SUB-91c2",
        "MARKER-NESTED-55d0",
        "1888777666",
    ];
    let signature = b"MARKER-SIGNATURE-0e4b";
    let payload = format!(
        r#"{{"email":"{}","sub":"{}","kubernetes.io":{{"pod":{{"name":"{}"}}}},"exp":{}}}"#,
        markers[0], markers[1], markers[2], markers[3]
    );
    let token = token(r#"{"alg":"RS256","kid":"key-a"}"#, &payload, signature);
    let result = inspect(&token, NOW, WINDOW).unwrap();
    let text = format!("{result:?}");
    assert!(
        text.contains("email") && text.contains("kubernetes.io"),
        "{text}"
    );
    assert!(
        text.contains("RS256") && text.contains("NotVerified"),
        "{text}"
    );
    for marker in markers {
        assert!(!text.contains(marker), "{marker} in {text}");
    }
    assert!(!text.contains("MARKER-SIGNATURE"), "{text}");
    for part in token.split('.') {
        assert!(!text.contains(part), "{text}");
    }
}

#[test]
fn errors_hold_no_part_of_the_input() {
    let marker = "MARKERpayload";
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256"}"#);
    let inputs = [
        format!("{header}.{marker}+.s"),
        format!("{marker}.{marker}"),
        token(r#"{"alg":"RS256"}"#, r#""MARKERpayload""#, b"s"),
        token(r#"{"alg":"RS256"}"#, r#"{"a":MARKERpayload}"#, b"s"),
    ];
    for input in inputs {
        let error = inspect(&input, NOW, WINDOW).unwrap_err();
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains(marker), "{text}");
            assert!(!text.contains(&header), "{text}");
        }
    }
}
