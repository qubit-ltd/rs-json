// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

mod control_character_escaper_tests;
mod decoder_api_tests;
mod diagnostic_policy_tests;
mod internal;
#[cfg(feature = "jcs")]
mod jcs_decoder_budget_tests;
#[cfg(feature = "jcs")]
mod jcs_decoder_tests;
mod json_decode_composition_tests;
mod json_decode_error_model_tests;
mod json_decode_error_tests;
mod json_decode_session_tests;
mod json_decoder_budget_tests;
mod json_decoder_tests;
mod json_preflight_tests;
mod json_root_kind_tests;
mod json_syntax_error_reason_tests;
mod json_syntax_error_tests;
mod json_validated_decode_tests;
mod json_validated_diagnostic_context_tests;
mod json_validated_options_tests;
mod json_validated_token_first_contract_tests;
mod markdown_fence_closing_tests;
mod markdown_fence_policy_tests;
mod normalized_json_document_tests;
mod normalizing_api_tests;
mod normalizing_json_decode_error_tests;
mod normalizing_json_decode_policy_tests;
mod normalizing_json_decoder_tests;
mod number_feature_contract_tests;
mod token_first_admission_tests;
