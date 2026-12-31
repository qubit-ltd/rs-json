// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Structured failures from strict JSON preflight.

use qubit_budget::ResourceQuantity;
use qubit_budget::json::JsonResource;
use thiserror::Error;

use super::JsonDecodeError;

/// A failure to preflight one complete JSON document.
///
/// Source offsets are zero-based and do not disclose token contents.
///
/// # Type Parameters
///
/// * `R` - Resource identity carried by the underlying decode error.
/// * `Q` - Quantity representation used by resource accounting.
///
/// # Examples
///
/// ```
/// use qubit_json::decode::{JsonDecoder, JsonPreflightError, JsonPreflightOptions};
///
/// let error = JsonDecoder::unlimited()
///     .preflight_utf8(br#"{"x":0,"x":1}"#, JsonPreflightOptions::default())
///     .unwrap_err();
/// assert!(matches!(error, JsonPreflightError::DuplicateKey { offset: 7 }));
/// ```
#[non_exhaustive]
#[derive(Debug, Error)]
pub enum JsonPreflightError<R = JsonResource, Q = usize>
where
    Q: ResourceQuantity,
{
    /// The input failed a configured budget, UTF-8 check, or lexical check.
    #[error(transparent)]
    Decode(
        /// The original failure, with its category and stage.
        #[from]
        JsonDecodeError<R, Q>,
    ),
    /// An object key repeated an earlier key in the same object.
    #[error("duplicate JSON object key at byte {offset}")]
    DuplicateKey {
        /// Byte offset of the second key's opening quote.
        offset: usize,
    },
    /// The configured policy rejects null literals.
    #[error("JSON null literal rejected at byte {offset}")]
    NullRejected {
        /// Byte offset of the rejected null literal.
        offset: usize,
    },
    /// Opening a container would exceed the configured cap.
    #[error("JSON container limit exceeded at byte {offset}: maximum {maximum}, observed {observed}")]
    ContainerLimit {
        /// Configured maximum of simultaneously open arrays and objects.
        maximum: usize,
        /// Number of open arrays and objects including the rejected container.
        observed: usize,
        /// Byte offset of the rejected opening bracket or brace.
        offset: usize,
    },
}
