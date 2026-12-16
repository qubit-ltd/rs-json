// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Compiles every public Markdown Rust example as a doctest.
//!
//! The external consumer imports budget types from its direct dependency and
//! exercises ordinary decoding and JCS encoding through public APIs.
//!
//! ```
//! use qubit_budget::json::{JsonDecodeLimits, JsonResource};
//! use qubit_json::decode::JsonDecoder;
//! use qubit_json::encode::JcsEncoder;
//! use serde_json::Value;
//!
//! let limits = JsonDecodeLimits::<JsonResource, usize>::new();
//! let mut decoder = JsonDecoder::with_limits(limits);
//! let value: Value = decoder.decode_str(r#"{"ok":true}"#)?;
//! let mut encoder = JcsEncoder::unlimited();
//! let canonical = encoder.to_vec(&value)?;
//! assert_eq!(canonical, br#"{"ok":true}"#);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![doc = include_str!("../../../../README.md")]
#![doc = include_str!("../../../../README.zh_CN.md")]
#![doc = include_str!("../../../../doc/benchmark_baseline.md")]
#![doc = include_str!("../../../../doc/benchmark_baseline.zh_CN.md")]
#![doc = include_str!("../../../../doc/json_design.md")]
#![doc = include_str!("../../../../doc/json_design.zh_CN.md")]
#![doc = include_str!("../../../../doc/number_contract.md")]
#![doc = include_str!("../../../../doc/number_contract.zh_CN.md")]
#![doc = include_str!("../../../../doc/user_guide.md")]
#![doc = include_str!("../../../../doc/user_guide.zh_CN.md")]
