// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Internal timing for checking number token delimiters.

/// Selects when a consumer scan verifies the byte after a number token.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum JsonLexicalDelimiterCheckTiming {
    /// Check the delimiter before number callbacks, range checks, or charging.
    #[default]
    Immediate,
    /// Check the delimiter after number callbacks and range admission.
    Deferred,
}
