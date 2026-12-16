// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Admission ordering for validated JSON decoding.

/// Chooses the admission order for validated JSON decoding.
///
/// For boolean and null literals, `Immediate` checks the following delimiter
/// while parsing the literal; `TokenFirst` admits the complete literal, then
/// checks the delimiter at the later grammar position. For numbers, both
/// policies defer following-delimiter checks. `TokenFirst` validates the
/// maximal numeric candidate's syntax before invoking the number policy
/// callback, while `Immediate` may invoke the callback with a valid number
/// prefix first.
///
/// # Examples
///
/// Both policies reject malformed JSON. `Immediate` reports the error while
/// parsing the value; `TokenFirst` first admits the complete `true` token and
/// reports the invalid following byte while checking the object separator.
/// The [validated decoding guide](https://github.com/qubit-ltd/rs-json/blob/main/doc/user_guide.md#inspect-original-number-tokens)
/// provides further context. The linked guide tracks the repository's main
/// branch and is additional reading, not a version-specific contract.
/// See also [`JsonValidatedDecodeOptions`](crate::decode::JsonValidatedDecodeOptions).
///
/// ```
/// use std::convert::Infallible;
///
/// use qubit_json::decode::JsonDecodeContext;
/// use qubit_json::decode::JsonDecodeErrorKind;
/// use qubit_json::decode::JsonDecoder;
/// use qubit_json::decode::JsonNumberPolicy;
/// use qubit_json::decode::JsonValidatedAdmissionPolicy;
/// use qubit_json::decode::JsonValidatedDecodeError;
/// use qubit_json::decode::JsonValidatedDecodeOptions;
///
/// for (policy, expected) in [
///     (JsonValidatedAdmissionPolicy::Immediate, JsonDecodeContext::Value),
///     (JsonValidatedAdmissionPolicy::TokenFirst, JsonDecodeContext::ObjectSeparator),
/// ] {
///     let options = JsonValidatedDecodeOptions::builder()
///         .admission_policy(policy)
///         .build();
///     let error = JsonDecoder::unlimited()
///         .decode_unique_validated_str(r#"{"a":truex}"#, &options, |_, _| {
///             Ok::<_, Infallible>(JsonNumberPolicy::Preserve)
///         })
///         .expect_err("both policies still require strict JSON");
///     match error {
///         JsonValidatedDecodeError::Decode { error, context } => {
///             assert_eq!(error.kind(), JsonDecodeErrorKind::InvalidJson);
///             assert_eq!(context, Some(expected));
///             assert_eq!(error.syntax_error().unwrap().context(), context);
///         }
///         other => panic!("unexpected error: {other:?}"),
///     }
/// }
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum JsonValidatedAdmissionPolicy {
    /// Uses the existing immediate syntax-checking order. Boolean and null
    /// literal delimiters are checked while parsing; a numeric policy callback
    /// may run on a valid prefix before a trailing character is rejected.
    #[default]
    Immediate,
    /// Admits a complete boolean or null literal, then checks its following
    /// delimiter at the later grammar position. For numbers, following-
    /// delimiter checks are deferred under both policies; this policy validates
    /// the maximal numeric candidate's syntax before the number policy
    /// callback, while `Immediate` may invoke the callback with a valid number
    /// prefix first. An invalid candidate such as `1-2` is rejected without
    /// calling the callback.
    TokenFirst,
}
