// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Public contract tests for strict JSON preflight.

use qubit_budget::json::JsonDecodeLimits;
use qubit_budget::json::JsonResource;
use qubit_json::decode::JsonDecodeErrorKind;
use qubit_json::decode::JsonDecodeStage;
use qubit_json::decode::JsonDecoder;
use qubit_json::decode::JsonNullPolicy;
use qubit_json::decode::JsonPreflightError;
use qubit_json::decode::JsonPreflightOptions;
use qubit_json::decode::JsonSyntaxErrorReason;

#[test]
fn test_preflight_rejects_decoded_duplicates_within_each_open_object() {
    let options = JsonPreflightOptions::default();
    let mut decoder = JsonDecoder::unlimited();
    let duplicate_keys = [
        (r#"{"a":1,"a":2}"#, 7),
        (r#"{"a":1,"\u0061":2}"#, 7),
        (r#"[{"a":1,"\u0061":2}]"#, 8),
        (r#"{"x":[{"😀":1,"\uD83D\uDE00":2}]}"#, 16),
        (r#"{"x":[0],"\u0078":2}"#, 9),
    ];
    for (input, offset) in duplicate_keys {
        let error = decoder.preflight_utf8(input.as_bytes(), options).unwrap_err();
        assert!(
            matches!(error, JsonPreflightError::DuplicateKey { offset: actual } if actual == offset),
            "{input}: {error:?}"
        );
    }

    let distinct_keys = [
        r#"{"a":[{"a":0},{"\u0061":1}],"b":{"a":2}}"#,
        r#"{"é":0,"e\u0301":1}"#,
        r#"{"$serde_json::private::Number":0}"#,
    ];
    for input in distinct_keys {
        assert!(decoder.preflight_utf8(input.as_bytes(), options).is_ok(), "{input}");
    }
}

#[test]
fn test_preflight_requires_one_complete_utf8_document() {
    let options = JsonPreflightOptions::default();
    let mut decoder = JsonDecoder::unlimited();
    for (input, reason) in [
        (b"0 1".as_slice(), JsonSyntaxErrorReason::TrailingCharacters),
        (b"[0".as_slice(), JsonSyntaxErrorReason::UnexpectedEnd),
        (b"[1e]".as_slice(), JsonSyntaxErrorReason::InvalidNumber),
        (br#""\ud800""#.as_slice(), JsonSyntaxErrorReason::UnpairedSurrogate),
    ] {
        let JsonPreflightError::Decode(error) = decoder.preflight_utf8(input, options).unwrap_err() else {
            panic!("expected a structured syntax failure for {input:?}");
        };
        assert_eq!(error.kind(), JsonDecodeErrorKind::InvalidJson);
        assert_eq!(error.syntax_error().unwrap().reason(), reason);
    }
    let error = decoder.preflight_utf8(b"\"\xff\"", options).unwrap_err();
    assert!(matches!(error, JsonPreflightError::Decode(error) if error.kind() == JsonDecodeErrorKind::InvalidUtf8));
}

#[test]
fn test_preflight_null_policy_applies_at_all_depths() {
    let allow = JsonPreflightOptions::default();
    let reject = allow.with_null_policy(JsonNullPolicy::Reject);
    let mut decoder = JsonDecoder::unlimited();
    for (input, offset) in [
        (b"null".as_slice(), 0),
        (br#"{"x":[null]}"#.as_slice(), 6),
        (br#"[{"x":null}]"#.as_slice(), 6),
    ] {
        assert!(decoder.preflight_utf8(input, allow).is_ok());
        let error = decoder.preflight_utf8(input, reject).unwrap_err();
        assert!(matches!(error, JsonPreflightError::NullRejected { offset: actual } if actual == offset));
    }
    assert!(decoder.preflight_utf8(br#"{"null":["null"]}"#, reject).is_ok());
}

#[test]
fn test_preflight_counts_open_arrays_and_objects_without_counting_leaves() {
    let maximum_one = JsonPreflightOptions::default().with_max_containers(1);
    let mut decoder = JsonDecoder::unlimited();
    for input in [
        b"0".as_slice(),
        b"[]".as_slice(),
        b"[0]".as_slice(),
        br#"{"x":1,"y":2,"z":3}"#.as_slice(),
    ] {
        assert!(decoder.preflight_utf8(input, maximum_one).is_ok());
    }
    for (input, offset) in [(b"[[]]".as_slice(), 1), (br#"{"x":[0]}"#.as_slice(), 5)] {
        let error = decoder.preflight_utf8(input, maximum_one).unwrap_err();
        assert!(matches!(
            error,
            JsonPreflightError::ContainerLimit {
                maximum: 1,
                observed: 2,
                offset: actual,
            } if actual == offset
        ));
    }
    assert!(
        decoder
            .preflight_utf8(b"[[],{},[]]", maximum_one.with_max_containers(2))
            .is_ok()
    );
    let maximum_zero = maximum_one.with_max_containers(0);
    assert!(decoder.preflight_utf8(b"0", maximum_zero).is_ok());
    assert!(matches!(
        decoder.preflight_utf8(b"[]", maximum_zero),
        Err(JsonPreflightError::ContainerLimit {
            maximum: 0,
            observed: 1,
            offset: 0,
        })
    ));
}

#[test]
fn test_preflight_accounts_for_raw_utf8_bytes_before_validation() {
    let options = JsonPreflightOptions::default();
    let input = " \"é\" ".as_bytes();
    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(input.len())
        .build();
    let mut decoder = JsonDecoder::with_limits(limits);
    assert!(decoder.preflight_utf8(input, options).is_ok());
    assert_eq!(decoder.session().input_budget().unwrap().used(), 6);

    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(input.len() - 1)
        .build();
    let mut decoder = JsonDecoder::with_limits(limits);
    let error = decoder.preflight_utf8(input, options).unwrap_err();
    assert!(matches!(
        error,
        JsonPreflightError::Decode(error)
            if error.kind() == JsonDecodeErrorKind::Budget && error.stage() == JsonDecodeStage::Input
    ));
    let error = decoder.preflight_utf8(b"\"\xff\"   ", options).unwrap_err();
    assert!(matches!(
        error,
        JsonPreflightError::Decode(error)
            if error.kind() == JsonDecodeErrorKind::Budget && error.stage() == JsonDecodeStage::Input
    ));
    assert_eq!(decoder.session().input_budget().unwrap().used(), 0);
}

#[test]
fn test_preflight_commits_value_budget_only_after_full_success() {
    let input = br#"{"x":1,"x":2}"#;
    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(64)
        .max_nodes(2)
        .build();
    let mut decoder = JsonDecoder::with_limits(limits);
    let options = JsonPreflightOptions::default();
    assert!(matches!(
        decoder.preflight_utf8(input, options),
        Err(JsonPreflightError::DuplicateKey { .. })
    ));
    assert_eq!(decoder.session().input_budget().unwrap().used(), input.len());
    assert_eq!(decoder.session().value_budget().used_nodes(), Some(0));
    assert!(decoder.preflight_utf8(b"[0]", options).is_ok());
    assert_eq!(decoder.session().value_budget().used_nodes(), Some(2));
    let error = decoder.preflight_utf8(b"0", options).unwrap_err();
    assert!(matches!(
        error,
        JsonPreflightError::Decode(error)
            if error.kind() == JsonDecodeErrorKind::Budget && error.stage() == JsonDecodeStage::Admission
    ));
    assert_eq!(decoder.session().value_budget().used_nodes(), Some(2));
}

#[test]
fn test_preflight_visitor_observes_original_numbers_and_finite_fallbacks() {
    let source = "[-0,-0.0,1.00E+2,5e-324,103.19061096818507,18446744073709551616,-9223372036854775809]";
    let options = JsonPreflightOptions::default();
    let mut observed = Vec::new();
    JsonDecoder::unlimited()
        .preflight_utf8_with_numbers(source.as_bytes(), options, |token| {
            assert_eq!(&source[token.offset()..token.offset() + token.raw().len()], token.raw());
            observed.push(token.raw().to_owned());
        })
        .unwrap();
    assert_eq!(
        observed,
        [
            "-0",
            "-0.0",
            "1.00E+2",
            "5e-324",
            "103.19061096818507",
            "18446744073709551616",
            "-9223372036854775809",
        ]
    );
    let wide: Vec<f64> = serde_json::from_str("[18446744073709551616,-9223372036854775809]").unwrap();
    assert!(wide.iter().all(|value| value.is_finite()));
}

#[test]
fn test_preflight_rejects_nonfinite_decimal_and_wide_integer_tokens() {
    let options = JsonPreflightOptions::default();
    let overflow = "9".repeat(309);
    let negative_overflow = format!("-{overflow}");
    let mut decoder = JsonDecoder::unlimited();
    for (input, reason) in [
        ("1e309", JsonSyntaxErrorReason::FloatOutOfRange),
        (&overflow, JsonSyntaxErrorReason::IntegerOutOfRange),
        (&negative_overflow, JsonSyntaxErrorReason::IntegerOutOfRange),
    ] {
        assert!(serde_json::from_str::<f64>(input).is_err());
        let error = decoder
            .preflight_utf8_with_numbers(input.as_bytes(), options, |_| panic!("rejected number visited"))
            .unwrap_err();
        let JsonPreflightError::Decode(error) = error else {
            panic!("expected structured out-of-range error");
        };
        assert_eq!(error.syntax_error().unwrap().reason(), reason);
    }
}
