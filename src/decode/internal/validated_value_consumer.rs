// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Lexical-event consumer that builds a validated safe JSON value.

use serde_json::from_slice;

use super::validated_consumer_error::ValidatedConsumerError;
use super::validated_container::ValidatedContainer;
use crate::decode::JsonDecodeContext;
use crate::decode::JsonNumberPolicy;
use crate::decode::JsonNumberToken;
use crate::decode::JsonPathSegment;
use crate::decode::JsonValidatedDecodeOptions;
use crate::decode::JsonValidatedLimit;
use crate::lexical::JsonLexicalConsumer;
use crate::lexical::JsonLexicalEvent;
use crate::lexical::JsonNumberModel;
use crate::value::SafeJsonValue;
use crate::value::internal::JsonValueMaterializationError;
use crate::value::internal::LexicalJsonValueBuilder;

/// Builds one validated value while tracking lexical traversal state.
///
/// The container stack records only unclosed containers. When path tracking is
/// disabled, callback paths are not built, while builder behavior, limits, and
/// container progression remain identical in the value builder, while this
/// consumer's path and container stack stay unallocated. Object key segments
/// are pushed only after key acceptance and are popped after the scalar or
/// whole child container ends when path tracking is enabled. The builder
/// protects partial materialization; this consumer never commits the
/// surrounding decode transaction.
///
/// # Type Parameters
///
/// - `F` is the number-policy callback used for each number token.
/// - `E` is the error type returned by that callback.
pub(super) struct ValidatedValueConsumer<F, E> {
    /// Guarded builder for the value under construction.
    builder: LexicalJsonValueBuilder,
    /// Callback applied to each number before representation range checks.
    policy: F,
    /// Additional validated limits and number model.
    options: JsonValidatedDecodeOptions,
    /// Current callback path, maintained only when `track_path` is enabled.
    path: Vec<JsonPathSegment>,
    /// Whether to build callback paths; does not affect value or limit state.
    track_path: bool,
    /// Unclosed containers; array indices advance after each complete value.
    containers: Vec<ValidatedContainer>,
    /// Count of both values and object keys seen so far.
    nodes: usize,
    /// Policy consumed by the next matching number event; exact mode resets to
    /// preserve.
    next_number_policy: JsonNumberPolicy,
    /// Associates the policy error type with this consumer.
    marker: std::marker::PhantomData<E>,
}

impl<F, E> ValidatedValueConsumer<F, E> {
    /// Creates a consumer with the engine's validated decode configuration.
    ///
    /// # Parameters
    ///
    /// - `options` supplies validated limits and decoding options.
    /// - `policy` selects how number tokens are handled.
    /// - `model` selects the JSON number representation model.
    /// - `track_path` controls whether callback paths are maintained.
    ///
    /// # Returns
    ///
    /// A consumer initialized with an empty traversal stack and
    /// preserve-number policy.
    pub(super) fn new(
        options: JsonValidatedDecodeOptions,
        policy: F,
        model: JsonNumberModel,
        track_path: bool,
    ) -> Self {
        Self {
            builder: LexicalJsonValueBuilder::new(model),
            policy,
            options,
            path: Vec::new(),
            track_path,
            containers: Vec::new(),
            nodes: 0,
            next_number_policy: JsonNumberPolicy::Preserve,
            marker: std::marker::PhantomData,
        }
    }

    /// Finishes guarded materialization and returns the completed safe value.
    ///
    /// The engine remains responsible for committing or rolling back its
    /// surrounding transaction.
    ///
    /// # Returns
    ///
    /// The safely materialized JSON value, or the builder's materialization
    /// error.
    ///
    /// # Errors
    ///
    /// Returns the materialization error when guarded value construction fails.
    pub(super) fn finish(self) -> Result<SafeJsonValue, JsonValueMaterializationError> {
        self.builder.finish_guarded()
    }

    /// Completes one scalar or container and advances/pops its parent path
    /// state.
    fn complete_value(&mut self) {
        if !self.track_path {
            return;
        }
        if let Some(parent) = self.containers.last_mut() {
            match parent {
                ValidatedContainer::Array { next_index } => {
                    self.path.pop();
                    *next_index = next_index.saturating_add(1);
                }
                ValidatedContainer::Object => {
                    self.path.pop();
                }
            }
        }
    }
}

impl<'input, F, E> JsonLexicalConsumer<'input> for ValidatedValueConsumer<F, E>
where
    F: for<'call> FnMut(&'call [JsonPathSegment], JsonNumberToken<'call>) -> Result<JsonNumberPolicy, E>,
{
    /// Internal failure category mapped by the decode engine to its public
    /// error.
    type Error = ValidatedConsumerError<E>;

    /// Counts a value and prepares its array path before consuming its event.
    ///
    /// # Parameters
    ///
    /// - `_depth` is the scanner depth; this consumer relies on its own
    ///   container stack.
    /// - `offset` is the source byte offset used when reporting a limit
    ///   violation.
    ///
    /// # Errors
    ///
    /// Returns a limit error when the value-and-key node count exceeds its
    /// maximum.
    fn before_value(&mut self, _depth: usize, offset: usize) -> Result<(), Self::Error> {
        if self.track_path
            && let Some(ValidatedContainer::Array { next_index }) = self.containers.last()
        {
            self.path.push(JsonPathSegment::Index(*next_index));
        }
        self.nodes = self.nodes.saturating_add(1);
        if let Some(maximum) = self.options.max_value_and_key_nodes()
            && self.nodes > maximum
        {
            return Err(ValidatedConsumerError::Limit {
                limit: JsonValidatedLimit::ValueAndKeyNodes,
                maximum,
                observed: self.nodes,
                offset,
            });
        }
        debug_assert!(self.track_path || (self.path.is_empty() && self.containers.is_empty()));
        Ok(())
    }

    /// Counts an object key toward the shared value-and-key node limit.
    ///
    /// # Parameters
    ///
    /// - `offset` is the source byte offset used when reporting a limit
    ///   violation.
    ///
    /// # Errors
    ///
    /// Returns a limit error when the value-and-key node count exceeds its
    /// maximum.
    fn before_key(&mut self, offset: usize) -> Result<(), Self::Error> {
        self.nodes = self.nodes.saturating_add(1);
        if let Some(maximum) = self.options.max_value_and_key_nodes()
            && self.nodes > maximum
        {
            return Err(ValidatedConsumerError::Limit {
                limit: JsonValidatedLimit::ValueAndKeyNodes,
                maximum,
                observed: self.nodes,
                offset,
            });
        }
        debug_assert!(self.track_path || (self.path.is_empty() && self.containers.is_empty()));
        Ok(())
    }

    /// Runs policy before the following number event performs representation
    /// checks.
    ///
    /// # Parameters
    ///
    /// - `token` is the validated source text of the number.
    /// - `offset` is the token's source byte offset.
    ///
    /// # Errors
    ///
    /// Returns the policy callback's error when it rejects the number token.
    fn before_number(&mut self, token: &'input str, offset: usize) -> Result<(), Self::Error> {
        self.next_number_policy = (self.policy)(&self.path, JsonNumberToken::from_validated(token, offset))
            .map_err(|source| ValidatedConsumerError::Policy { source, offset })?;
        debug_assert!(self.track_path || (self.path.is_empty() && self.containers.is_empty()));
        Ok(())
    }

    /// Applies one scanner event, completing path state only after its whole
    /// value.
    ///
    /// # Parameters
    ///
    /// - `event` is the next validated lexical event emitted by the scanner.
    ///
    /// # Errors
    ///
    /// Returns a policy, representation, limit, or materialization error when
    /// the event cannot be accepted under the configured decode rules.
    fn event(&mut self, event: JsonLexicalEvent<'input>) -> Result<(), Self::Error> {
        match event {
            JsonLexicalEvent::Number { token, offset }
                if self.next_number_policy == JsonNumberPolicy::ExactSafeInteger =>
            {
                let text = std::str::from_utf8(token).expect("scanner number token is UTF-8");
                let value = JsonNumberToken::from_validated(text, offset)
                    .exact_safe_integer()
                    .map_err(|source| ValidatedConsumerError::Exact { source, offset })?;
                self.builder.try_accept_number(value.into(), offset).map_err(|source| {
                    ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::Number,
                    }
                })?;
                self.next_number_policy = JsonNumberPolicy::Preserve;
                self.complete_value();
            }
            JsonLexicalEvent::Key { token, offset } => {
                let key = from_slice::<String>(token).expect("scanner admitted valid key token");
                let path_key = self.track_path.then(|| key.clone());
                self.builder.try_accept_decoded_key(key, offset).map_err(|source| {
                    ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::ObjectKey,
                    }
                })?;
                if let Some(key) = path_key {
                    self.path.push(JsonPathSegment::Key(key));
                }
            }
            JsonLexicalEvent::String { token, offset } => {
                self.builder
                    .try_accept(JsonLexicalEvent::String { token, offset })
                    .map_err(|source| ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::String,
                    })?;
                self.complete_value();
            }
            JsonLexicalEvent::BeginArray { .. } => {
                self.builder
                    .try_accept(event)
                    .map_err(|source| ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::Value,
                    })?;
                if self.track_path {
                    self.containers.push(ValidatedContainer::Array { next_index: 0 });
                }
            }
            JsonLexicalEvent::BeginObject { .. } => {
                self.builder
                    .try_accept(event)
                    .map_err(|source| ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::Value,
                    })?;
                if self.track_path {
                    self.containers.push(ValidatedContainer::Object);
                }
            }
            JsonLexicalEvent::EndArray { .. } | JsonLexicalEvent::EndObject { .. } => {
                self.builder
                    .try_accept(event)
                    .map_err(|source| ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::Value,
                    })?;
                if self.track_path {
                    self.containers.pop();
                }
                self.complete_value();
            }
            other => {
                self.builder
                    .try_accept(other)
                    .map_err(|source| ValidatedConsumerError::Materialization {
                        source,
                        context: JsonDecodeContext::Value,
                    })?;
                self.complete_value();
            }
        }
        debug_assert!(self.track_path || (self.path.is_empty() && self.containers.is_empty()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ValidatedValueConsumer;
    use crate::decode::JsonNumberPolicy;
    use crate::decode::JsonNumberToken;
    use crate::decode::JsonPathSegment;
    use crate::decode::JsonValidatedDecodeOptions;
    use crate::lexical::JsonLexicalConsumer;
    use crate::lexical::JsonLexicalEvent;
    use crate::lexical::JsonNumberModel;

    #[test]
    fn test_no_path_mode_does_not_allocate_traversal_state() {
        let mut consumer = ValidatedValueConsumer::new(
            JsonValidatedDecodeOptions::builder().build(),
            |path: &[JsonPathSegment], _: JsonNumberToken<'_>| {
                assert!(path.is_empty());
                Ok::<JsonNumberPolicy, ()>(JsonNumberPolicy::Preserve)
            },
            JsonNumberModel::Integer64WithFiniteFallback,
            false,
        );
        macro_rules! assert_no_traversal_state {
            () => {{
                assert!(consumer.path.is_empty());
                assert_eq!(consumer.path.capacity(), 0);
                assert!(consumer.containers.is_empty());
                assert_eq!(consumer.containers.capacity(), 0);
            }};
        }
        macro_rules! before_value {
            ($offset:expr) => {{
                consumer.before_value(0, $offset).unwrap_or_else(|_| panic!());
                assert_no_traversal_state!();
            }};
        }
        macro_rules! before_number {
            ($token:expr, $offset:expr) => {{
                consumer
                    .before_number($token, $offset)
                    .unwrap_or_else(|_| panic!());
                assert_no_traversal_state!();
            }};
        }
        macro_rules! consume {
            ($event:expr) => {{
                consumer.event($event).unwrap_or_else(|_| panic!());
                assert_no_traversal_state!();
            }};
        }

        before_value!(0);
        consume!(JsonLexicalEvent::BeginArray { offset: 0 });
        before_value!(1);
        consume!(JsonLexicalEvent::BeginObject { offset: 1 });
        consumer.before_key(2).unwrap_or_else(|_| panic!());
        assert_no_traversal_state!();
        consume!(JsonLexicalEvent::Key {
            token: br#""a""#,
            offset: 2
        });
        before_value!(3);
        consume!(JsonLexicalEvent::BeginArray { offset: 3 });
        before_value!(4);
        before_number!("1", 4);
        consume!(JsonLexicalEvent::Number { token: b"1", offset: 4 });
        before_value!(5);
        consume!(JsonLexicalEvent::BeginObject { offset: 5 });
        consumer.before_key(6).unwrap_or_else(|_| panic!());
        assert_no_traversal_state!();
        consume!(JsonLexicalEvent::Key {
            token: br#""b""#,
            offset: 6
        });
        before_value!(7);
        consume!(JsonLexicalEvent::Boolean { value: true, offset: 7 });
        consume!(JsonLexicalEvent::EndObject { offset: 8 });
        consume!(JsonLexicalEvent::EndArray { offset: 9 });
        consume!(JsonLexicalEvent::EndObject { offset: 10 });
        before_value!(11);
        consume!(JsonLexicalEvent::String {
            token: br#""x""#,
            offset: 11
        });
        consume!(JsonLexicalEvent::EndArray { offset: 12 });

        assert_eq!(consumer.nodes, 9);
        let value = consumer.finish().unwrap_or_else(|_| panic!());
        assert_eq!(value.as_value(), &serde_json::json!([{"a": [1, {"b": true}]}, "x"]));
    }
}
