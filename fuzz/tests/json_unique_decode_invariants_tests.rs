// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Deterministic regressions for unique-key JSON decode invariants.

use qubit_budget::json::JsonDecodeLimits;
use qubit_budget::json::JsonResource;
use qubit_json::decode::JsonDecodeErrorKind;
use qubit_json::decode::JsonDecoder;
use qubit_json::decode::JsonMaterializationErrorReason;
use qubit_json::decode::JsonNumberPolicy;
use qubit_json::decode::JsonPathSegment;
use qubit_json::decode::JsonValidatedAdmissionPolicy;
use qubit_json::decode::JsonValidatedDecodeOptions;
use qubit_json::value::DuplicateKeyRejectingJsonValue;
use qubit_json_fuzz::json_syntax_reference::validate_json_syntax;
use qubit_json_fuzz::json_unique_decode_invariants::assert_protected_decode_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_token_format_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_unique_decode_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_validated_admission_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::reference_number_events_error;
use qubit_json_fuzz::json_unique_decode_invariants::reference_number_events_match;
use serde::de::DeserializeSeed;

#[test]
fn test_unique_number_feature_regression() {
    for input in [b"1.5".as_slice(), b"-0", b"1e2"] {
        assert_unique_decode_invariants(input, input.len());
    }
}

#[test]
fn test_protected_number_path_feature_regression() {
    for input in [
        br#"{"z":1.5,"a":-0,"m":[1e2]}"#.as_slice(),
        br#"{"$serde_json::private::Number":"1.5","nested":[-0,1e2]}"#,
        br#"{"$serde_json::private::RawValue":"1.5"}"#,
        br#"{"$serde_json::private::RawValue":1.5}"#,
        br#"{"\u0024serde_json::private::RawValue":1.5}"#,
        br#"{"$serde_json::private::RawValue":1.5,"__qubit_literal_raw_value_key_0__":2.5}"#,
        br#"{"nested":{"$serde_json::private::RawValue":1.5}}"#,
    ] {
        assert_protected_decode_invariants(input);
    }
}

#[test]
fn test_protected_decode_invariants_compare_deep_values_safely() {
    let mut nested_arrays = Vec::with_capacity(4095);
    nested_arrays.extend(std::iter::repeat_n(b'[', 2047));
    nested_arrays.push(b'0');
    nested_arrays.extend(std::iter::repeat_n(b']', 2047));
    assert!(nested_arrays.len() <= 4096);
    assert!(
        nested_arrays
            .iter()
            .filter(|byte| matches!(**byte, b'{' | b'['))
            .count()
            >= 64
    );
    JsonDecoder::unlimited()
        .decode_value_utf8(&nested_arrays)
        .expect("deep array must decode through the protected type");
    assert_protected_decode_invariants(&nested_arrays);

    let mut nested_objects = Vec::with_capacity(256 * 9 + 1);
    for _ in 0..256 {
        nested_objects.extend_from_slice(br#"{"a":"#);
    }
    nested_objects.push(b'0');
    nested_objects.extend(std::iter::repeat_n(b'}', 256));
    assert!(nested_objects.len() <= 4096);
    assert!(
        nested_objects
            .iter()
            .filter(|byte| matches!(**byte, b'{' | b'['))
            .count()
            >= 64
    );
    JsonDecoder::unlimited()
        .decode_value_utf8(&nested_objects)
        .expect("deep one-key object chain must decode through the protected type");
    assert_protected_decode_invariants(&nested_objects);
}

#[test]
fn test_validated_admission_invariants_cover_both_modes() {
    let inputs: &[&[u8]] = &[
        b"",
        b"null",
        b"truex",
        br#"{"a":truex}"#,
        b"1x",
        b"1-2",
        b"1e+",
        b"1e400",
        b"\xff",
        b"\"ab",
        b"\"abc",
        b"\"ab\"",
        br#"{"a\u0062":[1,{"x":2}]}"#,
        br#"{"x":1,"\u0078":2}"#,
        br#"{"$serde_json::private::Number":"1.5"}"#,
    ];
    for input in inputs {
        assert_validated_admission_invariants(input);
        assert_validated_admission_invariants(input);
    }
}

/// Checks representative valid, invalid, duplicate, boundary, and budgeted
/// inputs.
#[test]
fn test_unique_decode_invariants_cover_fixed_contract_matrix() {
    let inputs: &[&[u8]] = &[
        br#"{"x":1,"\u0078":2}"#,
        br#"{"outer":{"x":1,"x":2}}"#,
        b"{\"unique-decode-sensitive-marker-7f3a\":1,\"unique-decode-sensitive-marker-7f3a\":2}",
        br#"{"$serde_json::private::Number":"1.5","$serde_json::private::RawValue":"{\"n\":2}"}"#,
        br#"[-9223372036854775808,18446744073709551615,-0,-0.0,1.5]"#,
        b"[9223372036854775808,-9223372036854775809,1e400]",
        b"\xff",
        b"null trailing",
        "{\"键\":1,\"键\":2}\n".as_bytes(),
        b"{\"line\":1,\r\n\"line\":2}",
    ];
    for input in inputs {
        assert_unique_decode_invariants(input, 0);
        assert_unique_decode_invariants(input, input.len());
    }
}

/// Checks the recursive materialization boundary with fixed shallow and deep
/// arrays.
#[test]
fn test_unique_decode_invariants_cover_depth_boundary() {
    let nested_arrays = |depth: usize| {
        let mut input = Vec::with_capacity(depth.saturating_mul(2).saturating_add(1));
        input.extend(std::iter::repeat_n(b'[', depth));
        input.push(b'0');
        input.extend(std::iter::repeat_n(b']', depth));
        input
    };

    for depth in [127, 128] {
        let input = nested_arrays(depth);
        assert_unique_decode_invariants(&input, 0);
        assert_unique_decode_invariants(&input, input.len());
        let result = JsonDecoder::unlimited().decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(&input);
        result.expect("both depths must materialize without a configured depth limit");
    }

    let limited = nested_arrays(4);
    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(limited.len())
        .max_depth(3)
        .build();
    let error = JsonDecoder::with_limits(limits)
        .decode_value_utf8(&limited)
        .expect_err("configured maximum depth must be enforced");
    let depth_budget_error = error.budget_error().and_then(|error| error.budget_error());
    assert!(
        depth_budget_error
            .is_some_and(|error| { error.resource() == &JsonResource::Depth && error.configured_limit() == 3 })
    );
}

/// Verifies duplicate, UTF-8, syntax, and numeric failures retain stable
/// classifications.
#[test]
fn test_unique_decode_invariants_classify_fixed_failures() {
    let duplicate = JsonDecoder::unlimited()
        .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(br#"{"x":1,"\u0078":2}"#)
        .expect_err("decoded duplicate keys must be rejected");
    assert_eq!(
        duplicate.materialization_error_reason(),
        Some(JsonMaterializationErrorReason::DuplicateKey)
    );

    let invalid_utf8 = b"\xff".as_slice();
    let error = JsonDecoder::unlimited()
        .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(invalid_utf8)
        .expect_err("invalid UTF-8 must be rejected");
    assert_eq!(error.kind(), JsonDecodeErrorKind::InvalidUtf8);
    assert_eq!(error.materialization_error_reason(), None);
    for input in [
        b"null trailing".as_slice(),
        b"1e400",
        b"18446744073709551616",
        b"-9223372036854775809",
    ] {
        let error = JsonDecoder::unlimited()
            .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input)
            .expect_err("invalid syntax or out-of-contract numbers must be rejected");
        assert_eq!(error.kind(), JsonDecodeErrorKind::InvalidJson);
        assert_eq!(error.materialization_error_reason(), None);
    }

    let oversized_integer = vec![b'1'; 62];
    assert_unique_decode_invariants(&oversized_integer, oversized_integer.len());
}

struct FailingSeed;

impl<'de> DeserializeSeed<'de> for FailingSeed {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, _deserializer: D) -> Result<(), D::Error> {
        Err(serde::de::Error::custom("intentional seed failure"))
    }
}

#[test]
fn test_failed_seed_session_reuse() {
    let first = b"true";
    let second = b"null";
    let total_input = first.len() + second.len();
    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(total_input)
        .max_nodes(usize::MAX)
        .build();
    let mut decoder = JsonDecoder::with_limits(limits);
    let failed = decoder.decode_unique_seed_utf8(FailingSeed, first);
    assert_eq!(
        failed.expect_err("the injected seed must fail").kind(),
        JsonDecodeErrorKind::Deserialize
    );
    assert_eq!(decoder.session().value_budget().used_nodes(), Some(0));
    assert_eq!(
        decoder.session().input_budget().map(|budget| budget.used()),
        Some(first.len())
    );
    let before_second_nodes = decoder.session().value_budget().used_nodes();
    let value = decoder
        .decode_unique_utf8::<serde_json::Value>(second)
        .expect("a failed seed must leave the session reusable");
    assert_eq!(value, serde_json::Value::Null);
    assert_eq!(decoder.session().value_budget().used_nodes(), Some(1));
    assert_eq!(before_second_nodes, Some(0));
    assert_eq!(
        decoder.session().input_budget().map(|budget| budget.used()),
        Some(total_input)
    );

    let one_input = second.len();
    let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(one_input)
        .max_nodes(usize::MAX)
        .build();
    let mut exhausted = JsonDecoder::with_limits(limits);
    exhausted
        .decode_unique_utf8::<serde_json::Value>(second)
        .expect("the first input exactly fits the session budget");
    let first_nodes = exhausted.session().value_budget().used_nodes();
    assert_eq!(first_nodes, Some(1));
    let rejection = exhausted
        .decode_unique_utf8::<serde_json::Value>(second)
        .expect_err("the next input must use the remaining cumulative budget");
    assert_eq!(rejection.kind(), JsonDecodeErrorKind::Budget);
    assert_eq!(exhausted.session().value_budget().used_nodes(), first_nodes);
    assert_eq!(
        exhausted.session().input_budget().map(|budget| budget.used()),
        Some(one_input),
        "rejected input must not reset or exceed cumulative input accounting",
    );
}

#[test]
fn test_number_reference_checks_duplicate_first_position_for_both_strategies() {
    let input = b"[1,1]";
    for policy in [
        JsonValidatedAdmissionPolicy::Immediate,
        JsonValidatedAdmissionPolicy::TokenFirst,
    ] {
        let options = JsonValidatedDecodeOptions::builder().admission_policy(policy).build();
        let mut decoder = JsonDecoder::unlimited();
        let mut events = Vec::new();
        decoder
            .decode_unique_validated_utf8(input, &options, |path, token| {
                events.push((path.to_vec(), token.raw().to_owned(), token.offset()));
                Ok::<_, std::convert::Infallible>(JsonNumberPolicy::Preserve)
            })
            .expect("both acceptance strategies accept [1,1]");
        assert_eq!(events.iter().map(|event| event.2).collect::<Vec<_>>(), [1, 3]);
        assert!(reference_number_events_match(input, &events));
    }
    let valid_events = vec![
        (vec![JsonPathSegment::Index(0)], "1".to_owned(), 1),
        (vec![JsonPathSegment::Index(1)], "1".to_owned(), 3),
    ];
    assert!(reference_number_events_match(input, &valid_events));
    let second_offset_wrong = vec![
        (vec![JsonPathSegment::Index(0)], "1".to_owned(), 1),
        (vec![JsonPathSegment::Index(1)], "1".to_owned(), 1),
    ];
    let error = reference_number_events_error(input, &second_offset_wrong)
        .expect("the second callback source offset must be checked");
    assert!(error.contains("span 1..2 != reference 3..4"), "{error}");
}

#[test]
fn test_number_reference_checks_repeated_values_at_distinct_source_offsets() {
    let input = b"[2,2,2]";
    assert_protected_decode_invariants(input);
    for policy in [
        JsonValidatedAdmissionPolicy::Immediate,
        JsonValidatedAdmissionPolicy::TokenFirst,
    ] {
        let options = JsonValidatedDecodeOptions::builder().admission_policy(policy).build();
        let mut decoder = JsonDecoder::unlimited();
        let mut events = Vec::new();
        decoder
            .decode_unique_validated_utf8(input, &options, |path, token| {
                events.push((path.to_vec(), token.raw().to_owned(), token.offset()));
                Ok::<_, std::convert::Infallible>(JsonNumberPolicy::Preserve)
            })
            .expect("both admission policies accept repeated numeric values");
        assert_eq!(events.iter().map(|event| event.2).collect::<Vec<_>>(), [1, 3, 5]);
        assert!(reference_number_events_match(input, &events));
    }
}

#[test]
fn test_formatter_accepts_shallow_inputs_with_many_opening_delimiters() {
    let string = format!(r#""{}""#, "[".repeat(64));
    let array = format!("[{}]", vec!["[]"; 64].join(","));
    for input in [string.as_bytes(), array.as_bytes()] {
        validate_json_syntax(input).expect("independent syntax reference accepts shallow input");
        assert_token_format_invariants(input);
    }
}

#[test]
fn test_number_reference_restores_raw_value_protocol_key_path() {
    let input = br#"{"$serde_json::private::RawValue":1}"#;
    let options = JsonValidatedDecodeOptions::builder().build();
    let mut decoder = JsonDecoder::unlimited();
    let mut events = Vec::new();
    decoder
        .decode_unique_validated_utf8(input, &options, |path, token| {
            events.push((path.to_vec(), token.raw().to_owned(), token.offset()));
            Ok::<_, std::convert::Infallible>(JsonNumberPolicy::Preserve)
        })
        .expect("the protocol-looking object key is a literal key");
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].0,
        [JsonPathSegment::Key("$serde_json::private::RawValue".to_owned())]
    );
    assert_eq!(events[0].1, "1");
    assert_eq!(events[0].2, 34);
    assert!(reference_number_events_match(input, &events));
}
