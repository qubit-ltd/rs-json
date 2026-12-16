// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Assertions shared by deterministic tests and the unique-key JSON fuzz
//! target.

use std::convert::Infallible;
use std::error::Error as StdError;
use std::fmt::Debug;

use qubit_budget::json::JsonDecodeLimits;
use qubit_budget::json::JsonResource;
use qubit_json::decode::JsonDecodeError;
use qubit_json::decode::JsonDecodeErrorKind;
use qubit_json::decode::JsonDecoder;
use qubit_json::decode::JsonMaterializationErrorReason;
use qubit_json::decode::JsonNumberPolicy;
use qubit_json::decode::JsonPathSegment;
use qubit_json::decode::JsonValidatedAdmissionPolicy;
use qubit_json::decode::JsonValidatedDecodeError;
use qubit_json::decode::JsonValidatedDecodeOptions;
use qubit_json::format::JsonPrettyErrorKind;
use qubit_json::format::JsonPrettyOptions;
use qubit_json::format::format_json_tokens;
use qubit_json::format::write_json_tokens;
use qubit_json::value::DuplicateKeyRejectingJsonValue;
use qubit_json::value::DuplicateKeyRejectingJsonValueSeed;
use qubit_json::value::SafeJsonValue;
use serde_json::Value;

use crate::json_number_contract::numbers_fit_contract;
use crate::json_number_contract::parse_strict_reference_number;
use crate::json_reference::replace_raw_value_protocol_key;
use crate::json_syntax_reference::validate_json_syntax;
use crate::unique_decode_reference::parse_unique_literal_value;

const MAX_REFERENCE_OPENING_DELIMITERS: usize = 64;
const RAW_VALUE_PROTOCOL_NAME: &str = "$serde_json::private::RawValue";
const REDACTED_DUPLICATE_FIXTURE: &[u8] =
    b"{\"unique-decode-sensitive-marker-7f3a\":1,\"unique-decode-sensitive-marker-7f3a\":2}";
const SENSITIVE_MARKER: &str = "unique-decode-sensitive-marker-7f3a";
type ValidatedLimitResult = (
    Result<SafeJsonValue, JsonValidatedDecodeError<Infallible, JsonResource, usize>>,
    JsonDecoder<'static, JsonResource, usize>,
);
type DecodeErrorSignature = (
    JsonDecodeErrorKind,
    Option<JsonMaterializationErrorReason>,
    Option<usize>,
    Option<usize>,
);

/// Checks unique-key decode entry points, independent reference semantics, and
/// accounting invariants.
pub fn assert_unique_decode_invariants(input: &[u8], max_nodes: usize) {
    let baseline_limits = decode_limits(input, usize::MAX);
    let mut baseline = JsonDecoder::with_limits(baseline_limits);
    let baseline_result = baseline.decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input);
    let baseline_nodes = baseline.session().value_budget().used_nodes();
    assert!(baseline_nodes.is_some(), "baseline must measure source nodes");
    if baseline_result.is_ok() {
        assert!(
            baseline_nodes.is_some_and(|nodes| nodes > 0),
            "a successful baseline must expose source node usage",
        );
    }
    assert_eq!(
        baseline.session().input_budget().map(|budget| budget.used()),
        Some(input.len()),
        "baseline must account for the complete input",
    );

    if let Ok(text) = std::str::from_utf8(input) {
        let mut decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
        let string_result = decoder.decode_unique_str::<DuplicateKeyRejectingJsonValue>(text);
        assert_results_equivalent(&baseline_result, &string_result);
        assert_failure_rollback(&string_result, decoder.session().value_budget().used_nodes());
        assert_input_accounted(&decoder, input.len());
    }

    let mut seed_decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
    let seed_result = seed_decoder.decode_unique_seed_utf8(DuplicateKeyRejectingJsonValueSeed::new(), input);
    assert_results_equivalent(&baseline_result, &seed_result);
    assert_failure_rollback(&seed_result, seed_decoder.session().value_budget().used_nodes());
    assert_input_accounted(&seed_decoder, input.len());

    if is_within_reference_domain(input) {
        let reference = parse_unique_literal_value(input);
        let reference_admitted = reference.as_ref().is_ok_and(|_| numbers_fit_contract(input));
        assert_eq!(
            baseline_result.is_ok(),
            reference_admitted,
            "shallow unique decode must match the independent literal-key reference",
        );
        if reference_admitted {
            let expected = reference.expect("admitted reference input must parse successfully");
            let mut comparison_decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
            let actual = comparison_decoder
                .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input)
                .expect("reference-accepted shallow input must decode");
            assert_values_equal(&actual.into_inner(), &expected);
        }
    }

    assert_failure_rollback(&baseline_result, baseline.session().value_budget().used_nodes());
    assert_redacted_duplicate_diagnostics(input);
    assert_equal_source_node_budget(input, &baseline_result, baseline_nodes);
    assert_node_budget_relation(input, max_nodes, &baseline_result, baseline_nodes);
    assert_protected_decode_invariants(input);
    assert_token_format_invariants(input);
    assert_validated_admission_invariants(input);
}

/// Checks that both validated admission policies agree on accepted values,
/// preserve input and value-budget accounting, and report number-token slices
/// that point into the original input.
pub fn assert_validated_admission_invariants(input: &[u8]) {
    if input.len() > 4096 {
        return;
    }
    for maximum in [None, Some(input.len() % 17)] {
        let mut first: Option<Option<SafeJsonValue>> = None;
        for policy in [
            JsonValidatedAdmissionPolicy::Immediate,
            JsonValidatedAdmissionPolicy::TokenFirst,
        ] {
            let mut builder = JsonValidatedDecodeOptions::builder().admission_policy(policy);
            if let Some(maximum) = maximum {
                builder = builder.max_encoded_string_bytes(maximum);
            }
            let options = builder.build();
            let mut decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
            let mut events = Vec::new();
            let result = decoder.decode_unique_validated_utf8(input, &options, |path, token| {
                events.push((path.to_vec(), token.raw().to_owned(), token.offset()));
                let end = token
                    .offset()
                    .checked_add(token.raw().len())
                    .expect("token range must not overflow");
                assert_eq!(input.get(token.offset()..end), Some(token.raw().as_bytes()));
                Ok::<_, Infallible>(JsonNumberPolicy::Preserve)
            });
            assert_input_accounted(&decoder, input.len());
            if result.is_err() {
                assert_eq!(decoder.session().value_budget().used_nodes(), Some(0));
            } else {
                assert!(
                    decoder
                        .session()
                        .value_budget()
                        .used_nodes()
                        .is_some_and(|nodes| nodes > 0)
                );
            }
            if let Err(JsonValidatedDecodeError::Limit {
                maximum,
                observed,
                offset,
                ..
            }) = &result
            {
                assert!(observed > maximum);
                assert!(*offset <= input.len());
            }
            let accepted = result.ok();
            if accepted.is_some() && is_within_reference_domain(input) {
                assert_number_events_match_reference(input, &events);
            }
            if maximum.is_none() {
                let mut baseline = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
                let expected = baseline.decode_value_utf8(input).ok();
                assert_eq!(accepted, expected);
            }
            if let Some(expected) = &first {
                assert_eq!(&accepted, expected);
            } else {
                first = Some(accepted);
            }
        }
    }
}

/// Checks protected and validated decode agreement, plus token-preserving
/// formatter invariants for a complete bounded input.
pub fn assert_protected_decode_invariants(input: &[u8]) {
    assert_protected_decode_invariants_with_report(input, |_| {});
}

fn assert_protected_decode_invariants_with_report(input: &[u8], mut report: impl FnMut(JsonValidatedAdmissionPolicy)) {
    if input.len() > 4096 {
        return;
    }
    let mut protected = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
    let actual = protected.decode_value_utf8(input);
    if let Ok(actual) = actual {
        for policy in [
            JsonValidatedAdmissionPolicy::Immediate,
            JsonValidatedAdmissionPolicy::TokenFirst,
        ] {
            let options = JsonValidatedDecodeOptions::builder().admission_policy(policy).build();
            let mut validated = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
            let mut events = Vec::new();
            let checked = validated.decode_unique_validated_utf8::<Infallible, _>(input, &options, |path, token| {
                events.push((path.to_vec(), token.raw().to_owned(), token.offset()));
                Ok(JsonNumberPolicy::Preserve)
            });
            let checked = checked.expect("Preserve validation must accept protected-path successes");
            assert_eq!(
                actual, checked,
                "admission policies must preserve the complete protected value"
            );
            report(policy);
            if is_within_reference_domain(input) {
                assert_values_equal(actual.as_value(), checked.as_value());
                assert_number_events_match_reference(input, &events);
            }
            for (_, raw, offset) in &events {
                assert_eq!(
                    input.get(*offset..offset.saturating_add(raw.len())),
                    Some(raw.as_bytes())
                );
            }
            if input == br#"[1,{"x":2},3]"# {
                assert_eq!(
                    events.iter().map(|event| event.0.clone()).collect::<Vec<_>>(),
                    vec![
                        vec![JsonPathSegment::Index(0)],
                        vec![JsonPathSegment::Index(1), JsonPathSegment::Key("x".to_owned())],
                        vec![JsonPathSegment::Index(2)],
                    ],
                    "number callback paths must follow source array order",
                );
                assert_eq!(
                    events.iter().map(|event| event.1.as_str()).collect::<Vec<_>>(),
                    ["1", "2", "3"]
                );
            }
            if input == br#"{"a\u0062":[4,5]}"# {
                assert_eq!(
                    events.iter().map(|event| event.0.clone()).collect::<Vec<_>>(),
                    vec![
                        vec![JsonPathSegment::Key("ab".to_owned()), JsonPathSegment::Index(0)],
                        vec![JsonPathSegment::Key("ab".to_owned()), JsonPathSegment::Index(1)],
                    ],
                    "escaped object keys must be decoded in callback paths",
                );
                assert_eq!(
                    events.iter().map(|event| event.1.as_str()).collect::<Vec<_>>(),
                    ["4", "5"]
                );
            }
        }
        assert_exact_integer_oracle(input);
    } else {
        assert_eq!(protected.session().value_budget().used_nodes(), Some(0));
        assert_eq!(
            protected.session().input_budget().map(|budget| budget.used()),
            Some(input.len())
        );
        let options = JsonValidatedDecodeOptions::builder().build();
        let mut validated = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
        let result = validated
            .decode_unique_validated_utf8::<Infallible, _>(input, &options, |_, _| Ok(JsonNumberPolicy::Preserve));
        assert!(
            matches!(result, Err(JsonValidatedDecodeError::Decode { .. })),
            "Preserve validation must report a decode failure for protected-path failures"
        );
        // The two entry points can fail at different stages, so compare only
        // the broad validated error class and each path's transaction state.
        assert_eq!(validated.session().value_budget().used_nodes(), Some(0));
        assert_eq!(
            validated.session().input_budget().map(|budget| budget.used()),
            Some(input.len()),
        );
        let limits = JsonDecodeLimits::<JsonResource, usize>::builder()
            .max_input_bytes(input.len().saturating_add(1))
            .max_nodes(usize::MAX)
            .build();
        let mut reusable = JsonDecoder::with_limits(limits);
        assert!(reusable.decode_value_utf8(input).is_err());
        assert_eq!(reusable.session().value_budget().used_nodes(), Some(0));
        reusable
            .decode_value_str("0")
            .expect("a failed protected decode must leave the session reusable");
        assert_eq!(
            reusable.session().input_budget().map(|budget| budget.used()),
            Some(input.len().saturating_add(1)),
        );
    }
}

#[cfg(test)]
mod tests {
    use qubit_json::decode::JsonValidatedAdmissionPolicy;

    use super::assert_protected_decode_invariants_with_report;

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
        assert_both_policies_completed(&nested_arrays);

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
        assert_both_policies_completed(&nested_objects);
    }

    fn assert_both_policies_completed(input: &[u8]) {
        let mut reports = Vec::new();
        assert_protected_decode_invariants_with_report(input, |policy| reports.push(policy));
        assert_eq!(
            reports,
            [
                JsonValidatedAdmissionPolicy::Immediate,
                JsonValidatedAdmissionPolicy::TokenFirst
            ],
            "each deep fixture must complete both protected value comparisons once, in order",
        );
    }
}

/// Compares each callback with numbers scanned from the original known-valid
/// JSON.
fn assert_number_events_match_reference(input: &[u8], events: &[(Vec<JsonPathSegment>, String, usize)]) {
    let expected = scan_reference_numbers(input);
    compare_number_events(input, events, &expected).unwrap_or_else(|error| panic!("{error}"));
}

#[derive(Debug)]
struct ReferenceNumber {
    path: Vec<JsonPathSegment>,
    start: usize,
    end: usize,
    value: serde_json::Number,
}

pub fn reference_number_events_match(input: &[u8], events: &[(Vec<JsonPathSegment>, String, usize)]) -> bool {
    compare_number_events(input, events, &scan_reference_numbers(input)).is_ok()
}

/// Returns a diagnostic when number callback events do not match the source
/// reference.
pub fn reference_number_events_error(input: &[u8], events: &[(Vec<JsonPathSegment>, String, usize)]) -> Option<String> {
    compare_number_events(input, events, &scan_reference_numbers(input)).err()
}

fn compare_number_events(
    input: &[u8],
    events: &[(Vec<JsonPathSegment>, String, usize)],
    expected: &[ReferenceNumber],
) -> Result<(), String> {
    if events.len() != expected.len() {
        return Err(format!(
            "expected {} number callbacks, got {}",
            expected.len(),
            events.len()
        ));
    }
    for ((path, raw, offset), reference) in events.iter().zip(expected) {
        if path != &reference.path {
            return Err(format!(
                "number callback path {path:?} != reference {:?}",
                reference.path
            ));
        }
        if *offset != reference.start || offset.saturating_add(raw.len()) != reference.end {
            return Err(format!(
                "number callback span {offset}..{} != reference {}..{}",
                offset.saturating_add(raw.len()),
                reference.start,
                reference.end
            ));
        }
        if input.get(reference.start..reference.end) != Some(raw.as_bytes()) {
            return Err(format!(
                "number callback token {raw:?} does not match original source span"
            ));
        }
        let actual = parse_strict_reference_number(raw)
            .map_err(|_| format!("number callback token {raw:?} violates number contract"))?;
        if actual != reference.value {
            return Err(format!(
                "number callback value {actual} != reference {}",
                reference.value
            ));
        }
    }
    Ok(())
}

/// Walks known-valid source bytes, skipping complete strings and retaining
/// number token offsets and decoded object paths in source order.
fn scan_reference_numbers(input: &[u8]) -> Vec<ReferenceNumber> {
    let (_, replacement_key) = replace_raw_value_protocol_key(input);
    let mut scanner = NumberScanner {
        input,
        offset: 0,
        numbers: Vec::new(),
        replacement_key,
    };
    scanner.skip_whitespace();
    scanner.value(&mut Vec::new());
    scanner.skip_whitespace();
    assert_eq!(
        scanner.offset,
        input.len(),
        "reference scanner must consume known-valid JSON"
    );
    scanner.numbers
}

struct NumberScanner<'a> {
    input: &'a [u8],
    offset: usize,
    numbers: Vec<ReferenceNumber>,
    replacement_key: String,
}
impl NumberScanner<'_> {
    fn skip_whitespace(&mut self) {
        while self.input.get(self.offset).is_some_and(u8::is_ascii_whitespace) {
            self.offset += 1;
        }
    }
    fn string(&mut self) -> String {
        let start = self.offset;
        self.offset += 1;
        let mut escaped = false;
        while let Some(&byte) = self.input.get(self.offset) {
            self.offset += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                break;
            }
        }
        serde_json::from_slice(&self.input[start..self.offset]).expect("known-valid string token")
    }
    fn value(&mut self, path: &mut Vec<JsonPathSegment>) {
        self.skip_whitespace();
        match self.input[self.offset] {
            b'"' => {
                self.string();
            }
            b'[' => {
                self.offset += 1;
                self.skip_whitespace();
                let mut index = 0;
                while self.input[self.offset] != b']' {
                    path.push(JsonPathSegment::Index(index));
                    self.value(path);
                    path.pop();
                    index += 1;
                    self.skip_whitespace();
                    if self.input[self.offset] == b',' {
                        self.offset += 1;
                        self.skip_whitespace();
                    }
                }
                self.offset += 1;
            }
            b'{' => {
                self.offset += 1;
                self.skip_whitespace();
                while self.input[self.offset] != b'}' {
                    let key = self.string();
                    self.skip_whitespace();
                    self.offset += 1;
                    let key = if key == RAW_VALUE_PROTOCOL_NAME {
                        self.replacement_key.clone()
                    } else {
                        key
                    };
                    path.push(JsonPathSegment::Key(key));
                    self.value(path);
                    path.pop();
                    self.skip_whitespace();
                    if self.input[self.offset] == b',' {
                        self.offset += 1;
                        self.skip_whitespace();
                    }
                }
                self.offset += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = self.offset;
                while self
                    .input
                    .get(self.offset)
                    .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    self.offset += 1;
                }
                let end = self.offset;
                let raw = std::str::from_utf8(&self.input[start..end]).expect("known-valid number is UTF-8");
                let value = parse_strict_reference_number(raw).expect("known-valid reference number");
                let mut restored_path = path.clone();
                for segment in &mut restored_path {
                    if let JsonPathSegment::Key(key) = segment
                        && key == &self.replacement_key
                    {
                        *key = RAW_VALUE_PROTOCOL_NAME.to_owned();
                    }
                }
                self.numbers.push(ReferenceNumber {
                    path: restored_path,
                    start,
                    end,
                    value,
                });
            }
            _ => {
                while self.input.get(self.offset).is_some_and(u8::is_ascii_alphabetic) {
                    self.offset += 1;
                }
            }
        }
    }
}

/// Applies an independent checked-i128 decimal oracle to the supported
/// reference domain; enormous coefficients or exponents are explicitly skipped.
fn assert_exact_integer_oracle(input: &[u8]) {
    let options = JsonValidatedDecodeOptions::builder().build();
    let mut decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
    let mut in_reference_domain = true;
    let mut all_exact = true;
    let mut expected_values = Vec::new();
    let result = decoder.decode_unique_validated_utf8::<Infallible, _>(input, &options, |path, token| {
        match reference_exact_integer(token.raw()) {
            Some(Some(value)) => expected_values.push((path.to_vec(), value)),
            Some(None) => all_exact = false,
            None => in_reference_domain = false,
        }
        Ok(JsonNumberPolicy::ExactSafeInteger)
    });
    if in_reference_domain {
        assert_eq!(
            result.is_ok(),
            all_exact,
            "exact-integer policy must match the independent oracle"
        );
        if let Ok(owner) = &result {
            for (path, expected) in expected_values {
                let actual = value_at_path(owner.as_value(), &path).and_then(Value::as_i64);
                assert_eq!(actual, Some(expected), "exact-safe-integer result at {path:?}");
            }
        }
    }
    if result.is_err() {
        assert_eq!(decoder.session().value_budget().used_nodes(), Some(0));
        assert_eq!(
            decoder.session().input_budget().map(|budget| budget.used()),
            Some(input.len())
        );
    }
}

/// Looks up a value using a typed path without recursively traversing the tree.
fn value_at_path<'value>(mut value: &'value Value, path: &[JsonPathSegment]) -> Option<&'value Value> {
    for segment in path {
        value = match (segment, value) {
            (JsonPathSegment::Key(key), Value::Object(object)) => object.get(key)?,
            (JsonPathSegment::Index(index), Value::Array(array)) => array.get(*index)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Returns `None` outside the checked-i128 reference domain, otherwise the
/// exact safe integer or `Some(None)` when the token is not safe/integral.
fn reference_exact_integer(raw: &str) -> Option<Option<i64>> {
    const MAX_SAFE: i128 = 9_007_199_254_740_991;
    let (mantissa, exponent) = match raw.find(['e', 'E']) {
        Some(index) => (&raw[..index], raw[index + 1..].parse::<i32>().ok()?),
        None => (raw, 0),
    };
    let negative = mantissa.starts_with('-');
    let digits = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let fractional = digits.find('.').map_or(0_i32, |index| {
        i32::try_from(digits.len() - index - 1).unwrap_or(i32::MAX)
    });
    let coefficient = digits.replace('.', "").parse::<i128>().ok()?;
    let scale = exponent.checked_sub(fractional)?;
    let magnitude = if scale >= 0 {
        coefficient.checked_mul(10_i128.checked_pow(scale as u32)?)?
    } else {
        let divisor = 10_i128.checked_pow(scale.unsigned_abs())?;
        if coefficient % divisor != 0 {
            return Some(None);
        }
        coefficient / divisor
    };
    if magnitude > MAX_SAFE {
        return Some(None);
    }
    let signed = if negative { -magnitude } else { magnitude };
    Some(Some(i64::try_from(signed).ok()?))
}

/// Checks token preservation, output-limit boundaries, and writer parity.
/// Reference success is a sufficient condition for required acceptance;
/// reference failure does not prove that formatting should fail. The input
/// bound, three-level display indentation, and output quota leave planning
/// headroom for every reference-accepted shallow input.
pub fn assert_token_format_invariants(input: &[u8]) {
    if input.len() > 4096 {
        return;
    }
    let options = JsonPrettyOptions::builder()
        .indent_width(2)
        .max_indent_levels(Some(3))
        .trailing_newline(false)
        .build()
        .expect("fixed formatting options are valid");
    const MAX_OUTPUT: usize = 131_072;
    let result = format_json_tokens(input, &options, Some(MAX_OUTPUT));
    assert_token_format_result(input, &options, MAX_OUTPUT, result);
}

fn assert_token_format_result(
    input: &[u8],
    options: &JsonPrettyOptions,
    max_output: usize,
    result: Result<Vec<u8>, qubit_json::format::JsonPrettyError>,
) {
    let syntax_reference = validate_json_syntax(input);
    if syntax_reference.is_ok() {
        assert!(
            result.is_ok(),
            "reference-accepted shallow JSON must format successfully",
        );
    }
    let Ok(output) = result else {
        let mut writer = Vec::new();
        let writer_result = write_json_tokens(&mut writer, input, options, Some(max_output));
        assert!(
            writer_result.is_err(),
            "formatter and writer must agree on failure; formatter error: {result:?}, writer result: {writer_result:?}",
        );
        assert!(writer.is_empty(), "planning failures must not write a prefix");
        if syntax_reference.is_err()
            && input.len() <= 4096
            && is_within_reference_domain(input)
            && max_output >= 131_072
        {
            let format_error = result.expect_err("failed formatter result was preserved");
            let writer_error = writer_result.expect_err("failed writer result was preserved");
            assert_eq!(format_error.kind(), JsonPrettyErrorKind::Syntax);
            assert_eq!(writer_error.kind(), JsonPrettyErrorKind::Syntax);
        }
        return;
    };
    validate_json_syntax(input).expect("formatter accepted malformed source JSON");
    validate_json_syntax(&output).expect("formatter produced malformed JSON");
    let mut writer = Vec::new();
    write_json_tokens(&mut writer, input, options, Some(max_output))
        .expect("the same valid plan must write successfully");
    assert_eq!(writer, output);
    let source_tokens = remove_external_json_whitespace(input);
    assert_eq!(remove_external_json_whitespace(&output), source_tokens);
    assert!(format_json_tokens(input, &options, Some(output.len())).is_ok());
    if !output.is_empty() {
        assert!(format_json_tokens(input, &options, Some(output.len() - 1)).is_err());
    }
}

/// Checks validated node and source-string limits independently, including
/// decoded object keys and quote-excluded encoded byte lengths.
pub fn assert_validated_limit_invariants() {
    let decode = |input: &[u8], options: &JsonValidatedDecodeOptions| {
        let mut decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
        let result = decoder
            .decode_unique_validated_utf8::<Infallible, _>(input, options, |_, _| Ok(JsonNumberPolicy::Preserve));
        (result, decoder)
    };

    let string = br#""ab""#;
    let accepted = JsonValidatedDecodeOptions::builder()
        .max_value_and_key_nodes(1)
        .max_encoded_string_bytes(2)
        .build();
    assert!(
        decode(string, &accepted).0.is_ok(),
        "root string uses one node and two token bytes"
    );
    let no_nodes = JsonValidatedDecodeOptions::builder().max_value_and_key_nodes(0).build();
    assert_limit_failure(
        &decode(string, &no_nodes),
        string,
        "node limit is enforced independently",
    );
    let short_string = JsonValidatedDecodeOptions::builder()
        .max_encoded_string_bytes(1)
        .build();
    assert_limit_failure(
        &decode(string, &short_string),
        string,
        "string token limit excludes quotes",
    );

    let object = br#"{"k":"v"}"#;
    let object_limit = JsonValidatedDecodeOptions::builder()
        .max_value_and_key_nodes(3)
        .max_encoded_string_bytes(1)
        .build();
    assert!(
        decode(object, &object_limit).0.is_ok(),
        "object, key, and value each consume one node"
    );
    let missing_key_node = JsonValidatedDecodeOptions::builder().max_value_and_key_nodes(2).build();
    assert_limit_failure(
        &decode(object, &missing_key_node),
        object,
        "decoded object keys count as nodes",
    );

    let escaped = br#""\u0061""#;
    let encoded_length = JsonValidatedDecodeOptions::builder()
        .max_encoded_string_bytes(6)
        .build();
    assert!(
        decode(escaped, &encoded_length).0.is_ok(),
        "string limit counts source token bytes"
    );
    let decoded_length = JsonValidatedDecodeOptions::builder()
        .max_encoded_string_bytes(1)
        .build();
    assert_limit_failure(
        &decode(escaped, &decoded_length),
        escaped,
        "escaped source length exceeds decoded length",
    );
}

fn assert_limit_failure(result: &ValidatedLimitResult, input: &[u8], message: &str) {
    assert!(result.0.is_err(), "{message}");
    assert_eq!(result.1.session().value_budget().used_nodes(), Some(0), "{message}");
    assert_eq!(
        result.1.session().input_budget().map(|budget| budget.used()),
        Some(input.len()),
        "{message}",
    );
}

/// Removes only JSON whitespace outside strings, preserving all token bytes.
fn remove_external_json_whitespace(input: &[u8]) -> Vec<u8> {
    let mut inside = false;
    let mut escaped = false;
    let mut tokens = Vec::with_capacity(input.len());
    for &byte in input {
        if inside {
            tokens.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                inside = false;
            }
        } else if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
            tokens.push(byte);
            inside = byte == b'"';
        }
    }
    tokens
}

fn decode_limits(input: &[u8], max_nodes: usize) -> JsonDecodeLimits<JsonResource, usize> {
    JsonDecodeLimits::<JsonResource, usize>::builder()
        .max_input_bytes(input.len())
        .max_nodes(max_nodes)
        .build()
}

fn assert_input_accounted(decoder: &JsonDecoder<'_, JsonResource, usize>, input_bytes: usize) {
    assert_eq!(
        decoder.session().input_budget().map(|budget| budget.used()),
        Some(input_bytes),
        "a failed decode must retain its accepted input-byte charge",
    );
}

fn is_within_reference_domain(input: &[u8]) -> bool {
    input
        .iter()
        .filter(|byte| matches!(**byte, b'{' | b'['))
        .take(MAX_REFERENCE_OPENING_DELIMITERS)
        .count()
        < MAX_REFERENCE_OPENING_DELIMITERS
}

fn error_signature<T>(result: &Result<T, JsonDecodeError>) -> Option<DecodeErrorSignature> {
    result.as_ref().err().map(|error| {
        (
            error.kind(),
            error.materialization_error_reason(),
            error.line(),
            error.column(),
        )
    })
}

fn assert_results_equivalent<T>(left: &Result<T, JsonDecodeError>, right: &Result<T, JsonDecodeError>)
where
    T: PartialEq + Debug,
{
    assert_eq!(error_signature(left), error_signature(right));
    assert_eq!(left.as_ref().ok(), right.as_ref().ok());
}

fn assert_values_equal(actual: &Value, expected: &Value) {
    assert_eq!(actual, expected, "unique output must equal the literal reference value");
    match (actual, expected) {
        (Value::Number(actual), Value::Number(expected)) => {
            assert_eq!(
                actual.is_i64(),
                expected.is_i64(),
                "signed-integer category must be preserved"
            );
            assert_eq!(
                actual.is_u64(),
                expected.is_u64(),
                "unsigned-integer category must be preserved"
            );
            assert_eq!(actual.is_f64(), expected.is_f64(), "number category must be preserved");
            if actual.is_f64() {
                assert_eq!(
                    actual
                        .as_f64()
                        .expect("floating number has an f64 value")
                        .is_sign_negative(),
                    expected
                        .as_f64()
                        .expect("reference float has an f64 value")
                        .is_sign_negative(),
                    "floating-point sign, including negative zero, must be preserved",
                );
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            for (actual, expected) in actual.iter().zip(expected) {
                assert_values_equal(actual, expected);
            }
        }
        (Value::Object(actual), Value::Object(expected)) => {
            for (key, actual) in actual {
                assert_values_equal(actual, &expected[key]);
            }
        }
        _ => {}
    }
}

fn assert_failure_rollback<T>(result: &Result<T, JsonDecodeError>, used_nodes: Option<usize>) {
    if result.is_err() {
        assert_eq!(
            used_nodes,
            Some(0),
            "failed materialization must not commit value nodes"
        );
    }
}

fn assert_redacted_duplicate_diagnostics(input: &[u8]) {
    if input != REDACTED_DUPLICATE_FIXTURE {
        return;
    }
    let mut decoder = JsonDecoder::with_limits(decode_limits(input, usize::MAX));
    let error = decoder
        .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input)
        .expect_err("the fixed sensitive duplicate-key fixture must fail");
    assert_eq!(
        error.materialization_error_reason(),
        Some(JsonMaterializationErrorReason::DuplicateKey)
    );
    assert!(!error.to_string().contains(SENSITIVE_MARKER));
    assert!(!format!("{error:?}").contains(SENSITIVE_MARKER));
    assert!(
        !error
            .source()
            .is_some_and(|source| source.to_string().contains(SENSITIVE_MARKER))
    );
}

fn assert_node_budget_relation(
    input: &[u8],
    max_nodes: usize,
    baseline_result: &Result<DuplicateKeyRejectingJsonValue, JsonDecodeError>,
    baseline_nodes: Option<usize>,
) {
    let mut constrained = JsonDecoder::with_limits(decode_limits(input, max_nodes));
    let constrained_result = constrained.decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input);
    assert_eq!(
        constrained.session().input_budget().map(|budget| budget.used()),
        Some(input.len()),
        "node-limited decoding must account for the full input",
    );
    match baseline_result {
        Ok(expected) if max_nodes >= baseline_nodes.expect("baseline measures nodes") => {
            let actual = constrained_result.expect("sufficient source-node budget must succeed");
            assert_eq!(actual, *expected);
            assert_eq!(constrained.session().value_budget().used_nodes(), baseline_nodes);
        }
        Ok(_) => {
            let error = constrained_result.expect_err("insufficient source-node budget must reject");
            assert_eq!(error.kind(), JsonDecodeErrorKind::Budget);
            assert_eq!(constrained.session().value_budget().used_nodes(), Some(0));
        }
        Err(_) => {
            assert!(
                constrained_result.is_err(),
                "stricter node limits must not admit baseline failures"
            );
            assert_eq!(constrained.session().value_budget().used_nodes(), Some(0));
        }
    }
}

fn assert_equal_source_node_budget(
    input: &[u8],
    baseline_result: &Result<DuplicateKeyRejectingJsonValue, JsonDecodeError>,
    baseline_nodes: Option<usize>,
) {
    let Some(expected_nodes) = baseline_nodes else {
        return;
    };
    if let Ok(expected) = baseline_result {
        let mut exact = JsonDecoder::with_limits(decode_limits(input, expected_nodes));
        let actual = exact
            .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input)
            .expect("a budget equal to measured source nodes must succeed");
        assert_eq!(actual, *expected);
        assert_eq!(exact.session().value_budget().used_nodes(), Some(expected_nodes));
        assert_eq!(
            exact.session().input_budget().map(|budget| budget.used()),
            Some(input.len()),
        );
        if let Some(below_nodes) = expected_nodes.checked_sub(1) {
            let mut below = JsonDecoder::with_limits(decode_limits(input, below_nodes));
            let error = below
                .decode_unique_utf8::<DuplicateKeyRejectingJsonValue>(input)
                .expect_err("a budget below measured source nodes must reject");
            assert_eq!(error.kind(), JsonDecodeErrorKind::Budget);
            assert_eq!(below.session().value_budget().used_nodes(), Some(0));
            assert_eq!(
                below.session().input_budget().map(|budget| budget.used()),
                Some(input.len()),
            );
        }
    }
}
