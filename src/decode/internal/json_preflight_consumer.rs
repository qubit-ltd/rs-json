// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Non-materializing consumer for strict JSON preflight.

use std::borrow::Cow;
use std::collections::HashSet;
use std::marker::PhantomData;
use std::str::from_utf8;

use qubit_budget::ResourceQuantity;
use serde_json::from_slice;

use crate::decode::JsonNullPolicy;
use crate::decode::JsonNumberToken;
use crate::decode::JsonPreflightError;
use crate::decode::JsonPreflightOptions;
use crate::lexical::JsonLexicalConsumer;
use crate::lexical::JsonLexicalEvent;

/// Validates document rules and retains keys only for objects still open.
///
/// # Type Parameters
///
/// * `'input` - Lifetime of the original document bytes.
/// * `F` - Synchronous number visitor.
/// * `R` - Resource identity used by preflight errors.
/// * `Q` - Quantity representation used by preflight errors.
pub(in crate::decode) struct JsonPreflightConsumer<'input, F, R, Q> {
    /// Duplicate-detection sets for open objects, from outermost to innermost.
    objects: Vec<HashSet<Cow<'input, str>>>,
    /// Count of currently open arrays and objects.
    open_containers: usize,
    /// Rules for this document.
    options: JsonPreflightOptions,
    /// Synchronous visitor for accepted number tokens.
    visit: F,
    /// Resource types of the errors returned by this consumer.
    resource: PhantomData<fn() -> (R, Q)>,
}

impl<F, R, Q> JsonPreflightConsumer<'_, F, R, Q> {
    /// Creates a consumer for a single document.
    ///
    /// # Parameters
    ///
    /// * `options` - Null and container rules to apply.
    /// * `visit` - Visitor for source number tokens.
    ///
    /// # Returns
    ///
    /// The consumer with empty container state.
    pub(in crate::decode) fn new(options: JsonPreflightOptions, visit: F) -> Self {
        Self {
            objects: Vec::new(),
            open_containers: 0,
            options,
            visit,
            resource: PhantomData,
        }
    }
}

impl<'input, F, R, Q> JsonLexicalConsumer<'input> for JsonPreflightConsumer<'input, F, R, Q>
where
    F: for<'call> FnMut(JsonNumberToken<'call>),
    Q: ResourceQuantity,
{
    /// Reports input policy failures with their original byte offsets.
    type Error = JsonPreflightError<R, Q>;

    /// Leaves value-level accounting to the scanner.
    ///
    /// # Parameters
    ///
    /// * `_depth` - Root-inclusive value depth.
    /// * `_offset` - Source byte offset of the value.
    ///
    /// # Returns
    ///
    /// `Ok(())` so the scanner can admit the value.
    fn before_value(&mut self, _depth: usize, _offset: usize) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Defers duplicate detection until after key spelling has been checked.
    ///
    /// # Parameters
    ///
    /// * `_offset` - Source byte offset of the key.
    ///
    /// # Returns
    ///
    /// `Ok(())` so the scanner can admit the key.
    fn before_key(&mut self, _offset: usize) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Defers visiting until the scanner has checked the number's range.
    ///
    /// # Parameters
    ///
    /// * `_token` - Number spelling borrowed from the source.
    /// * `_offset` - Source byte offset of the number.
    ///
    /// # Returns
    ///
    /// `Ok(())` so the scanner can check the range.
    fn before_number(&mut self, _token: &'input str, _offset: usize) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Applies preflight policy and visits accepted number tokens.
    ///
    /// # Parameters
    ///
    /// * `event` - Validated lexical token or container boundary.
    ///
    /// # Returns
    ///
    /// `Ok(())` after the event is accepted.
    ///
    /// # Errors
    ///
    /// Returns the first duplicate key, forbidden null, or container
    /// cap violation reported by the consumer.
    fn event(&mut self, event: JsonLexicalEvent<'input>) -> Result<(), Self::Error> {
        match event {
            JsonLexicalEvent::BeginArray { offset } | JsonLexicalEvent::BeginObject { offset } => {
                self.open_containers += 1;
                if let Some(maximum) = self.options.max_containers
                    && self.open_containers > maximum
                {
                    return Err(JsonPreflightError::ContainerLimit {
                        maximum,
                        observed: self.open_containers,
                        offset,
                    });
                }
                if matches!(event, JsonLexicalEvent::BeginObject { .. }) {
                    self.objects.push(HashSet::new());
                }
            }
            JsonLexicalEvent::EndArray { .. } => {
                self.open_containers -= 1;
            }
            JsonLexicalEvent::EndObject { .. } => {
                self.open_containers -= 1;
                self.objects.pop();
            }
            JsonLexicalEvent::Key { token, offset } => {
                let key = if token.contains(&b'\\') {
                    Cow::Owned(from_slice::<String>(token).expect("scanner admitted a valid JSON key"))
                } else {
                    Cow::Borrowed(from_utf8(&token[1..token.len() - 1]).expect("key contents are valid UTF-8"))
                };
                let keys = self
                    .objects
                    .last_mut()
                    .expect("scanner emits keys inside an open object");
                if !keys.insert(key) {
                    return Err(JsonPreflightError::DuplicateKey { offset });
                }
            }
            JsonLexicalEvent::Null { offset } if self.options.null_policy == JsonNullPolicy::Reject => {
                return Err(JsonPreflightError::NullRejected { offset });
            }
            JsonLexicalEvent::Number { token, offset } => {
                let raw = from_utf8(token).expect("scanner admitted a valid JSON number");
                (self.visit)(JsonNumberToken::from_validated(raw, offset));
            }
            _ => {}
        }
        Ok(())
    }
}
