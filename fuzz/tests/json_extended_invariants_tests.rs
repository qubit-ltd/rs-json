// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Fixed cross-path samples for the extended JSON fuzz invariants.

use qubit_json::decode::JsonDecodeErrorKind;
use qubit_json::decode::JsonDecoder;
use qubit_json::decode::JsonNumberPolicy;
use qubit_json::decode::JsonValidatedDecodeOptions;
use qubit_json::format::JsonPrettyErrorKind;
use qubit_json::format::JsonPrettyOptions;
use qubit_json::format::format_json_tokens;
use qubit_json::format::write_json_tokens;
use qubit_json_fuzz::json_encode_invariants::assert_json_encode_invariants;
use qubit_json_fuzz::json_reference::parse_literal_value;
use qubit_json_fuzz::json_unique_decode_invariants::assert_protected_decode_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_token_format_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_unique_decode_invariants;
use qubit_json_fuzz::json_unique_decode_invariants::assert_validated_limit_invariants;

#[test]
fn test_extended_invariants_cover_fixed_decode_and_token_matrix() {
    assert_validated_limit_invariants();
    let accepted = b"[9007199254740991,9007199254740992,-9007199254740991,-9007199254740992,1.00e2,0.1,-0]";
    let rejected = b"[1e999999]";
    JsonDecoder::unlimited()
        .decode_value_utf8(accepted)
        .expect("the accepted numeric matrix must decode successfully");
    let rejected_error = JsonDecoder::unlimited()
        .decode_value_utf8(rejected)
        .expect_err("the oversized exponent sample must be rejected");
    assert_eq!(rejected_error.kind(), JsonDecodeErrorKind::InvalidJson);

    let options = JsonValidatedDecodeOptions::builder().build();
    let mut tokens = Vec::new();
    JsonDecoder::unlimited()
        .decode_unique_validated_utf8::<std::convert::Infallible, _>(accepted, &options, |_, token| {
            tokens.push(token.raw().to_owned());
            Ok(JsonNumberPolicy::Preserve)
        })
        .expect("Preserve validation must accept the numeric matrix");
    assert_eq!(
        tokens,
        [
            "9007199254740991",
            "9007199254740992",
            "-9007199254740991",
            "-9007199254740992",
            "1.00e2",
            "0.1",
            "-0",
        ],
        "validated decoding must visit every original number token in order",
    );

    let samples: &[&[u8]] = &[
        br#"[1,{"x":2},3]"#,
        br#"{"a\u0062":[4,5]}"#,
        br#"{"escaped\"key":1,"nested":[{"n":2}],"tail":3}"#,
        br#"{"x":1,"\u0078":2}"#,
        br#"{"$serde_json::private::Number":"1.5"}"#,
        accepted,
        rejected,
        b"[ \t1,\r\n { \"x\" : \"a \\\" b\" } , 3 ]",
        b"[0,0,0,0,]",
        b"null trailing",
    ];
    for sample in samples {
        assert_protected_decode_invariants(sample);
        assert_token_format_invariants(sample);
        assert_unique_decode_invariants(sample, sample.len());
    }
}

#[test]
fn test_extended_invariants_cover_encode_transaction_projection_inputs() {
    for (selector, json) in [
        (0_u8, br#"[1,{"x":2},3]"#.as_slice()),
        (1, br#"{"escaped\"key":"a\nb"}"#),
        (2, b"[9007199254740991,1.00e2,-0.0]"),
        (3, br#"{"$serde_json::private::Number":"1.5"}"#),
    ] {
        let mut input = vec![0; 9];
        input[0] = selector;
        input.extend_from_slice(json);
        assert_json_encode_invariants(&input);
    }
}

#[test]
fn test_formatter_accepts_reference_valid_matrix() {
    let samples: &[&[u8]] = &[
        br#"{"s":"a\/b"}"#,
        br#"{"s":"\u0061"}"#,
        br#"{"x":1,"x":2}"#,
        br#"{"$serde_json::private::RawValue":"null"}"#,
        br#"[{},[],null]"#,
        br#"{"s":"a b\tc"}"#,
    ];
    for sample in samples {
        assert!(parse_literal_value(sample).is_ok());
        assert_token_format_invariants(sample);
    }

    let string_with_delimiters = format!("\"{}\"", "[".repeat(64));
    let sibling_arrays = format!("[{}]", std::iter::repeat_n("[]", 64).collect::<Vec<_>>().join(","));
    for sample in [&string_with_delimiters, &sibling_arrays] {
        assert!(qubit_json_fuzz::json_syntax_reference::validate_json_syntax(sample.as_bytes()).is_ok());
        assert_token_format_invariants(sample.as_bytes());
    }
    assert_token_format_invariants(b"[1,");
}

#[test]
fn test_formatter_reference_is_one_way_for_wide_numbers() {
    let options = JsonPrettyOptions::builder().build().unwrap();
    let formatted = format_json_tokens(b"1e400", &options, Some(131_072)).unwrap();
    assert_eq!(formatted, b"1e400");
    assert_token_format_invariants(b"1e400");
}

#[test]
fn test_formatter_syntax_oracle_covers_wide_numbers_and_literal_keys() {
    let samples: &[&[u8]] = &[
        b"18446744073709551616",
        br#"{"nested":[1e400]}"#,
        br#"{"x":1,"x":2}"#,
        br#"{"$serde_json::private::RawValue":"null"}"#,
    ];
    for sample in samples {
        assert_token_format_invariants(sample);
    }
}

#[test]
fn test_formatter_rejects_malformed_json_documents() {
    let options = JsonPrettyOptions::builder().build().unwrap();
    for sample in [b"{} {}".as_slice(), b"[1,]", br#""\q""#, b"01", b"1e+"] {
        assert!(
            format_json_tokens(sample, &options, Some(131_072)).is_err(),
            "formatter must reject malformed JSON: {:?}",
            std::str::from_utf8(sample).unwrap_or("<invalid UTF-8>"),
        );
    }

    let sample = b"1e+";
    assert!(qubit_json_fuzz::json_syntax_reference::validate_json_syntax(sample).is_err());
    let format_error = format_json_tokens(sample, &options, Some(131_072))
        .expect_err("the syntax reference rejects the fixed exponent sample");
    assert_eq!(format_error.kind(), JsonPrettyErrorKind::Syntax);
    let mut writer = Vec::new();
    let writer_error = write_json_tokens(&mut writer, sample, &options, Some(131_072))
        .expect_err("the writer must reject the same malformed exponent");
    assert_eq!(writer_error.kind(), JsonPrettyErrorKind::Syntax);
    assert!(writer.is_empty(), "syntax rejection must not write a prefix");
}
