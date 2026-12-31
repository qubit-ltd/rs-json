// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Checks the ordinary dependency feature graph with a separate consumer.

#[cfg(feature = "compat")]
use std::convert::Infallible;

#[cfg(feature = "compat")]
use qubit_json::decode::JsonDecoder;
#[cfg(feature = "compat")]
use qubit_json::decode::JsonNumberPolicy;
#[cfg(feature = "compat")]
use qubit_json::decode::JsonPreflightOptions;
#[cfg(feature = "compat")]
use qubit_json::decode::JsonValidatedDecodeOptions;
#[cfg(feature = "compat")]
use qubit_json::decode::NormalizingJsonDecodePolicy;
#[cfg(feature = "compat")]
use qubit_json::decode::NormalizingJsonDecoder;

const INPUT: &str = "103.19061096818507";
const ROUNDTRIP_BITS: u64 = 0x4059_cc32_f858_a748;
const LEGACY_BITS: u64 = 0x4059_cc32_f858_a749;

#[test]
fn test_serde_json_direct_consumer_keeps_the_expected_bit_pattern() {
    let value: serde_json::Value = serde_json::from_slice(INPUT.as_bytes()).unwrap();
    let bits = value.as_f64().unwrap().to_bits();
    println!("serde_json direct consumer: {bits:016x}");
    let (expected_bits, expected_text) = if cfg!(any(feature = "default-qubit", feature = "external-roundtrip")) {
        (ROUNDTRIP_BITS, INPUT)
    } else {
        (LEGACY_BITS, "103.19061096818508")
    };
    assert_eq!(bits, expected_bits);
    assert_eq!(value.to_string(), expected_text);
}

#[cfg(feature = "compat")]
#[test]
fn test_unique_decoder_preserves_source_token_and_has_stable_bits() {
    let options = JsonValidatedDecodeOptions::builder().build();
    let mut tokens = Vec::new();
    let owner = JsonDecoder::unlimited()
        .decode_unique_validated_str(INPUT, &options, |path, token| {
            assert!(path.is_empty());
            tokens.push((token.offset(), token.raw().to_owned()));
            Ok::<_, Infallible>(JsonNumberPolicy::Preserve)
        })
        .unwrap();
    let bits = owner.as_value().as_f64().unwrap().to_bits();
    println!("strict unique decoder: {bits:016x}");
    assert_eq!(bits, ROUNDTRIP_BITS);
    assert_eq!(tokens, [(0, INPUT.to_owned())]);
}

#[cfg(feature = "compat")]
#[test]
fn test_preflight_preserves_original_token_without_changing_serde_rounding() {
    let input = INPUT.as_bytes();
    let mut numbers = Vec::new();
    JsonDecoder::unlimited()
        .preflight_utf8_with_numbers(input, JsonPreflightOptions::default(), |token| {
            numbers.push((token.offset(), token.raw().to_owned()));
        })
        .unwrap();
    assert_eq!(numbers, [(0, INPUT.to_owned())]);

    let direct: f64 = serde_json::from_slice(input).unwrap();
    let typed = JsonDecoder::unlimited().decode_utf8::<f64>(input).unwrap();
    let last_wins = JsonDecoder::unlimited().decode_value_last_wins_utf8(input).unwrap();
    let policy = NormalizingJsonDecodePolicy::builder().build();
    let mut normalizer: NormalizingJsonDecoder<'_> = NormalizingJsonDecoder::with_limits(policy, Default::default());
    let normalized = normalizer.decode_value(INPUT).unwrap();
    assert_eq!(typed.to_bits(), direct.to_bits());
    assert_eq!(last_wins.as_value().as_f64().unwrap().to_bits(), direct.to_bits());
    assert_eq!(normalized.as_f64().unwrap().to_bits(), direct.to_bits());
}

#[cfg(feature = "compat")]
#[test]
fn test_preflight_matches_serde_f64_admission_at_the_wide_integer_overflow_boundary() {
    let input = format!("17976931348623157000{}", "0".repeat(289));
    let serde_result = serde_json::from_str::<f64>(&input);
    let preflight = JsonDecoder::unlimited().preflight_utf8(input.as_bytes(), JsonPreflightOptions::default());
    assert_eq!(
        preflight.is_ok(),
        serde_result.is_ok(),
        "preflight: {preflight:?}, serde_json: {serde_result:?}"
    );
}
