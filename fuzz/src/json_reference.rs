// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! JSON reference parsing that treats every object key as literal data.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use serde::Deserializer as _;
use serde::de::DeserializeSeed;
use serde::de::Error;
use serde::de::MapAccess;
use serde::de::SeqAccess;
use serde::de::Visitor;
use serde_json::Map;
use serde_json::Number;
use serde_json::Value;
use serde_json::value::RawValue;

/// Maximum number of nested containers accepted by this bounded fuzz oracle.
const MAX_REFERENCE_CONTAINER_DEPTH: usize = 127;
const RAW_VALUE_PROTOCOL_KEY: &[u8] = br#""$serde_json::private::RawValue""#;
const RAW_VALUE_PROTOCOL_NAME: &str = "$serde_json::private::RawValue";
const REPLACEMENT_KEY_PREFIX: &str = "__qubit_literal_raw_value_key_";
const REPLACEMENT_KEY_PREFIX_BYTES: &[u8] = br#""__qubit_literal_raw_value_key_"#;

/// Parses complete JSON bytes without interpreting private Serde object keys.
///
/// Object keys always remain literal data, while numbers follow the active
/// serde_json feature configuration. The bounded oracle accepts at most 127
/// containers; callers should keep fuzz inputs finite and small.
///
/// Returns a serde_json error for invalid syntax, invalid strings or numbers,
/// trailing input, or inputs beyond the reference parser's recursion limit.
pub fn parse_literal_value(input: &[u8]) -> Result<Value, serde_json::Error> {
    parse_literal_value_with_metrics(input).map(|(value, _)| value)
}

/// Source-event resource measurements collected before duplicate keys replace
/// earlier members in the returned value tree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LiteralSourceMetrics {
    /// Maximum depth of any source value, including scalar values.
    pub value_depth: usize,
    /// Maximum number of simultaneously open source containers.
    pub container_peak: usize,
    /// Number of source values, counting replaced values.
    pub nodes: usize,
    /// Maximum number of source elements in one array.
    pub sequence_items: usize,
    /// Maximum number of source members in one object, including duplicates.
    pub map_entries: usize,
    /// Maximum decoded key byte length.
    pub key_bytes: usize,
    /// Maximum decoded string byte length.
    pub string_bytes: usize,
    /// Maximum original number-token byte length.
    pub number_bytes: usize,
    /// Sum of decoded key, string, and original number-token bytes.
    pub payload_bytes: usize,
}

/// Parses a literal-key value and measures all source events before
/// last-wins replacement.
pub fn parse_literal_value_with_metrics(input: &[u8]) -> Result<(Value, LiteralSourceMetrics), serde_json::Error> {
    let mut metrics = LiteralSourceMetrics::default();
    let (parser_input, replacement_key) = replace_raw_value_protocol_key(input);
    let mut parser = serde_json::Deserializer::from_slice(parser_input.as_ref());
    let value = LiteralValueSeed {
        container_depth: 0,
        metrics: &mut metrics,
        replacement_key: &replacement_key,
    }
    .deserialize(&mut parser)?;
    parser.end()?;
    Ok((value, metrics))
}

/// Prevents serde_json's RawValue scanner from treating a literal object key
/// as a nested RawValue protocol token. It restores the original key in the
/// literal-value visitor after parsing.
pub(crate) fn replace_raw_value_protocol_key(input: &[u8]) -> (Cow<'_, [u8]>, String) {
    let (protocol_spans, used_replacement_keys) = scan_protocol_object_keys(input);
    let mut suffix = 0_usize;
    let replacement_key = loop {
        let candidate = format!("{REPLACEMENT_KEY_PREFIX}{suffix}__");
        if !used_replacement_keys.contains(&candidate) {
            break candidate;
        }
        suffix += 1;
    };
    if protocol_spans.is_empty() {
        return (Cow::Borrowed(input), replacement_key);
    }

    let replacement = serde_json::to_vec(&replacement_key).expect("string key serialization cannot fail");
    let mut escaped = Vec::with_capacity(input.len().saturating_add(replacement.len()));
    let mut cursor = 0;
    for (start, end) in protocol_spans {
        escaped.extend_from_slice(&input[cursor..start]);
        escaped.extend_from_slice(&replacement);
        cursor = end;
    }
    escaped.extend_from_slice(&input[cursor..]);
    (Cow::Owned(escaped), replacement_key)
}

/// Scans object-key string tokens for literal or escaped `RawValue` protocol
/// keys and existing replacement-key collisions.
fn scan_protocol_object_keys(input: &[u8]) -> (Vec<(usize, usize)>, HashSet<String>) {
    let mut protocol_spans = Vec::new();
    let mut used_replacement_keys = HashSet::new();
    let mut offset = 0;
    while offset < input.len() {
        if input[offset] != b'"' {
            offset += 1;
            continue;
        }
        let Some(end) = next_json_string_span(input, offset) else {
            break;
        };
        if is_object_key_span(input, end) {
            let token = &input[offset..end];
            if token == RAW_VALUE_PROTOCOL_KEY {
                protocol_spans.push((offset, end));
            } else if token.contains(&b'\\') {
                if let Ok(decoded) = serde_json::from_slice::<String>(token) {
                    if decoded == RAW_VALUE_PROTOCOL_NAME {
                        protocol_spans.push((offset, end));
                    } else if decoded.starts_with(REPLACEMENT_KEY_PREFIX) {
                        used_replacement_keys.insert(decoded);
                    }
                }
            } else if token.starts_with(REPLACEMENT_KEY_PREFIX_BYTES)
                && let Ok(decoded) = serde_json::from_slice::<String>(token)
            {
                used_replacement_keys.insert(decoded);
            }
        }
        offset = end;
    }
    (protocol_spans, used_replacement_keys)
}

/// Returns the exclusive end offset of a JSON string token starting at `start`.
fn next_json_string_span(input: &[u8], start: usize) -> Option<usize> {
    let mut index = start.checked_add(1)?;
    while index < input.len() {
        match input[index] {
            b'\\' => {
                index = index.checked_add(2)?;
            }
            b'"' => return Some(index + 1),
            _ => {
                index += 1;
            }
        }
    }
    None
}

/// Reports whether a string token ending at `end` is followed by a colon.
fn is_object_key_span(input: &[u8], end: usize) -> bool {
    let mut suffix = end;
    while input.get(suffix).is_some_and(u8::is_ascii_whitespace) {
        suffix += 1;
    }
    input.get(suffix) == Some(&b':')
}

/// Serializes and reparses a value while treating every object key literally.
pub fn roundtrip_literal_value(value: &Value) -> Result<Value, serde_json::Error> {
    let encoded = serde_json::to_vec(value)?;
    parse_literal_value(&encoded)
}

/// Parses one raw value while preserving the distinction between numbers and
/// objects that use serde_json's private protocol-looking keys.
struct LiteralValueSeed<'metrics> {
    container_depth: usize,
    metrics: &'metrics mut LiteralSourceMetrics,
    replacement_key: &'metrics str,
}

impl<'de> DeserializeSeed<'de> for LiteralValueSeed<'_> {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.metrics.nodes += 1;
        self.metrics.value_depth = self.metrics.value_depth.max(self.container_depth + 1);
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        let text = raw.get().trim();
        let first = text.as_bytes().first().copied();
        if first.is_some_and(|byte| matches!(byte, b'-' | b'0'..=b'9')) {
            let number = serde_json::from_str::<Number>(text).map_err(D::Error::custom)?;
            let bytes = text.len();
            self.metrics.number_bytes = self.metrics.number_bytes.max(bytes);
            self.metrics.payload_bytes += bytes;
            return Ok(Value::Number(number));
        }
        if matches!(first, Some(b'[' | b'{')) && self.container_depth >= MAX_REFERENCE_CONTAINER_DEPTH {
            return Err(D::Error::custom("literal reference container depth exceeded"));
        }
        let mut parser = serde_json::Deserializer::from_str(text);
        let value = parser
            .deserialize_any(LiteralValueVisitor {
                container_depth: self.container_depth,
                metrics: self.metrics,
                replacement_key: self.replacement_key,
            })
            .map_err(D::Error::custom)?;
        parser.end().map_err(D::Error::custom)?;
        Ok(value)
    }
}

/// Builds a Value tree without treating any object key as a protocol token.
struct LiteralValueVisitor<'metrics> {
    container_depth: usize,
    metrics: &'metrics mut LiteralSourceMetrics,
    replacement_key: &'metrics str,
}

impl<'de> Visitor<'de> for LiteralValueVisitor<'_> {
    type Value = Value;

    /// Describes the accepted wire value in parser errors.
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    /// Preserves JSON null.
    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    /// Preserves booleans.
    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    /// Preserves signed integers.
    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    /// Preserves unsigned integers.
    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    /// Preserves finite floating-point values and rejects non-JSON numbers.
    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    /// Copies strings whose escapes and Unicode were checked by the parser.
    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        self.metrics.string_bytes = self.metrics.string_bytes.max(value.len());
        self.metrics.payload_bytes += value.len();
        Ok(Value::String(value.to_owned()))
    }

    /// Recursively parses array elements using the literal-key visitor.
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Value, A::Error> {
        self.metrics.container_peak = self.metrics.container_peak.max(self.container_depth + 1);
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(LiteralValueSeed {
            container_depth: self.container_depth + 1,
            metrics: self.metrics,
            replacement_key: self.replacement_key,
        })? {
            values.push(value);
            self.metrics.sequence_items = self.metrics.sequence_items.max(values.len());
        }
        Ok(Value::Array(values))
    }

    /// Preserves every object key, including private protocol-looking strings.
    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Value, A::Error> {
        self.metrics.container_peak = self.metrics.container_peak.max(self.container_depth + 1);
        let mut values = Map::new();
        let mut entry_count = 0;
        while let Some(key) = object.next_key::<String>()? {
            entry_count += 1;
            self.metrics.map_entries = self.metrics.map_entries.max(entry_count);
            let key = if key == self.replacement_key {
                RAW_VALUE_PROTOCOL_NAME.to_owned()
            } else {
                key
            };
            self.metrics.key_bytes = self.metrics.key_bytes.max(key.len());
            self.metrics.payload_bytes += key.len();
            let value = object.next_value_seed(LiteralValueSeed {
                container_depth: self.container_depth + 1,
                metrics: self.metrics,
                replacement_key: self.replacement_key,
            })?;
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}
