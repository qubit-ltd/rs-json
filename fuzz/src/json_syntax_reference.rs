// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Independent JSON syntax validation for fuzz and test support.
//!
//! This reference checks complete JSON syntax without materializing numbers or
//! object values. `RawValue` bounds complete-document parsing without number
//! materialization; original string tokens are also decoded independently as
//! Rust strings so isolated surrogates are rejected. Its parser has a recursion
//! limit, so callers must keep the shallow reference-domain boundary.

use serde_json::value::RawValue;

use crate::json_reference::replace_raw_value_protocol_key;

/// Checks complete JSON syntax without materializing numbers or objects.
#[inline]
pub fn validate_json_syntax(input: &[u8]) -> Result<(), serde_json::Error> {
    let (parser_input, _) = replace_raw_value_protocol_key(input);
    let _: &RawValue = serde_json::from_slice(parser_input.as_ref())?;
    let mut offset = 0;
    while offset < input.len() {
        if input[offset] != b'"' {
            offset += 1;
            continue;
        }
        let Some(end) = next_string_end(input, offset) else {
            return Err(serde_json::from_slice::<String>(&input[offset..]).unwrap_err());
        };
        let _: String = serde_json::from_slice(&input[offset..end])?;
        offset = end;
    }
    Ok(())
}

fn next_string_end(input: &[u8], start: usize) -> Option<usize> {
    let mut index = start + 1;
    while index < input.len() {
        match input[index] {
            b'\\' => index = index.checked_add(2)?,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}
