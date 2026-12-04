// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Cross-API composition and compatibility contract tests.

use qubit_budget::json::JsonResource;
use qubit_budget::json::JsonValueBudget;
use qubit_budget::json::JsonValueLimits;

use crate::decode::JsonDecoder;
use crate::lexical::JsonLexicalScanError;
use crate::lexical::JsonLexicalScanner;
use crate::lexical::JsonNumberModel;
use crate::value::SafeJsonValue;
use crate::value::internal::JsonValueMaterializationError;
use crate::value::internal::LexicalJsonValueBuilder;

#[test]
fn test_builder_consumer_stops_at_first_materialization_failure() {
    let mut budget = JsonValueBudget::new(JsonValueLimits::<JsonResource, usize>::new());
    let mut transaction = budget.transaction();
    let mut builder = LexicalJsonValueBuilder::new(JsonNumberModel::Integer64);
    let result = JsonLexicalScanner::new(&mut transaction, false)
        .with_delimiter_check_timing(crate::lexical::JsonLexicalDelimiterCheckTiming::Deferred)
        .scan_with_consumer(br#"{"x":0,"x":1,"tail":]"#, &mut builder);

    assert!(matches!(
        result,
        Err(JsonLexicalScanError::Consumer(
            JsonValueMaterializationError::DuplicateKey { .. }
        ))
    ));
}

#[test]
fn test_last_wins_replacement_unwinds_with_protected_partial_tree() {
    SafeJsonValue::panic_after_guarded_inserts_for_test(3);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = JsonDecoder::unlimited().decode_value_last_wins_utf8(br#"{"x":[0],"x":null}"#);
    }));
    assert!(result.is_err(), "the injected panic should occur after replacement");
    SafeJsonValue::assert_guarded_insert_panic_consumed_for_test();
}
