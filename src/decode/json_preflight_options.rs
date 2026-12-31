// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Options for strict JSON preflight.

use super::JsonNullPolicy;

/// Document rules applied in addition to the decoder's resource budget.
///
/// By default, null literals are allowed and there is no separate container
/// cap. The cap counts simultaneously open arrays and objects, including a
/// container root. Scalar values, including leaves, do not increase this
/// count. The decoder's general value depth budget, if configured, also
/// applies.
///
/// # Examples
///
/// ```
/// use qubit_json::decode::{JsonDecoder, JsonPreflightOptions};
///
/// let options = JsonPreflightOptions::default().with_max_containers(1);
/// let mut decoder = JsonDecoder::unlimited();
/// assert!(decoder.preflight_utf8(b"[0]", options).is_ok());
/// assert!(decoder.preflight_utf8(b"[[]]", options).is_err());
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct JsonPreflightOptions {
    /// Policy for null literals.
    pub(super) null_policy: JsonNullPolicy,
    /// Optional cap on simultaneously open arrays and objects.
    pub(super) max_containers: Option<usize>,
}

impl JsonPreflightOptions {
    /// Sets the policy for null literals at all depths.
    ///
    /// # Parameters
    ///
    /// * `policy` - Whether to allow or reject null literals.
    ///
    /// # Returns
    ///
    /// The options with the supplied null policy.
    #[must_use]
    #[inline]
    pub const fn with_null_policy(mut self, policy: JsonNullPolicy) -> Self {
        self.null_policy = policy;
        self
    }

    /// Sets the maximum number of simultaneously open arrays and objects.
    ///
    /// # Parameters
    ///
    /// * `maximum` - The cap, where zero admits only scalar roots.
    ///
    /// # Returns
    ///
    /// The options with the supplied container cap.
    #[must_use]
    #[inline]
    pub const fn with_max_containers(mut self, maximum: usize) -> Self {
        self.max_containers = Some(maximum);
        self
    }
}
