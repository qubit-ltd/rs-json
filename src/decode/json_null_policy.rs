// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Null-literal policy for JSON preflight.

/// Selects whether JSON preflight accepts null literals.
///
/// The policy applies to the root and to all nested array elements and object
/// values.
///
/// # Examples
///
/// ```
/// use qubit_json::decode::{JsonDecoder, JsonNullPolicy, JsonPreflightOptions};
///
/// let options = JsonPreflightOptions::default().with_null_policy(JsonNullPolicy::Reject);
/// assert!(JsonDecoder::unlimited().preflight_utf8(br#"{"x":[null]}"#, options).is_err());
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum JsonNullPolicy {
    /// Allow null literals at any depth.
    #[default]
    Allow,
    /// Reject null literals at any depth.
    Reject,
}
