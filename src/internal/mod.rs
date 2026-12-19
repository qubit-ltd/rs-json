// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Shared implementation details used across JSON domains.

mod json_lexeme_length;
mod json_lexeme_length_writer;
mod json_map_key;
mod json_private_protocol_kind;
mod json_private_protocol_phase;
mod json_private_protocol_state;
mod serde_json_compat;
mod strict_json_number;

pub(crate) use json_lexeme_length::JsonLexemeLength;
pub(crate) use json_lexeme_length_writer::JsonLexemeLengthWriter;
pub(crate) use json_map_key::JsonMapKey;
pub(crate) use json_private_protocol_kind::JsonPrivateProtocolKind;
pub(crate) use json_private_protocol_phase::JsonPrivateProtocolPhase;
pub(crate) use json_private_protocol_state::JsonPrivateProtocolState;
#[cfg(test)]
pub(crate) use serde_json_compat::SERDE_JSON_NUMBER_TOKEN;
pub(crate) use serde_json_compat::SERDE_JSON_RAW_VALUE_TOKEN;
pub(crate) use strict_json_number::StrictJsonNumber;
/// Converts a structured transfer failure to the closest owned I/O cause.
///
/// Direct I/O and flush failures retain their original error object. Wrapper
/// failures retain their transfer context as the source of a new I/O error.
///
/// # Parameters
///
/// * `error` - Structured failure returned by a byte transfer operation.
///
/// # Returns
///
/// The underlying I/O cause when available, or an I/O error wrapping the
/// structured transfer failure.
pub(crate) fn transfer_error_into_io(error: qubit_io::TransferError) -> std::io::Error {
    use qubit_io::TransferError;

    match error {
        TransferError::Io { cause, .. } | TransferError::Flush { cause, .. } => cause,
        TransferError::Drain { cause, .. } => transfer_error_into_io(*cause),
        TransferError::RecoveryRequired { cause, progress } => match std::sync::Arc::try_unwrap(cause) {
            Ok(cause) => transfer_error_into_io(cause),
            Err(cause) => std::io::Error::new(cause.kind(), TransferError::RecoveryRequired { cause, progress }),
        },
        other => std::io::Error::new(other.kind(), other),
    }
}
