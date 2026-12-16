// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Provides reusable full-tree JSON budget accounting.

use qubit_budget::MeasuredBudgetError;
use qubit_budget::ResourceQuantity;
use qubit_budget::json::JsonResource;
use qubit_budget::json::JsonValueBudget;
use qubit_budget::json::JsonValueLimits;
use serde_json::Value;

use super::JsonTreeReader;

/// Fully accounts materialized JSON trees using an internally owned budget.
///
/// # Type Parameters
///
/// * `R` - Resource identity tracked by the owned value budget.
/// * `Q` - Quantity representation used for resource accounting.
///
/// # Examples
///
/// ```
/// use qubit_budget::json::JsonResource;
/// use qubit_budget::json::JsonValueLimits;
/// use qubit_json::value::traverse::JsonTreeBudgetTracker;
/// use serde_json::json;
///
/// let mut tracker = JsonTreeBudgetTracker::<JsonResource, usize>::new(
///     JsonValueLimits::default(),
/// );
/// assert!(tracker.account(&json!({"ok": true})).is_ok());
/// # Ok::<(), qubit_budget::MeasuredBudgetError<JsonResource, usize>>(())
/// ```
pub struct JsonTreeBudgetTracker<R = JsonResource, Q = usize>
where
    Q: ResourceQuantity,
{
    /// Internally owned budget accumulating successful tree-accounting runs.
    budget: JsonValueBudget<R, Q>,
}

impl<R, Q> JsonTreeBudgetTracker<R, Q>
where
    R: Clone,
    Q: ResourceQuantity,
{
    /// Creates a full-tree tracker with fresh budget state.
    ///
    /// # Parameters
    ///
    /// * `limits` - Resource limits used by the owned budget.
    ///
    /// # Returns
    ///
    /// A tracker initialized with the supplied limits.
    #[inline]
    #[must_use]
    pub fn new(limits: JsonValueLimits<R, Q>) -> Self {
        Self {
            budget: JsonValueBudget::new(limits),
        }
    }

    /// Returns the owned budget for read-only inspection.
    ///
    /// # Returns
    ///
    /// A shared reference to the accumulated budget state.
    #[must_use]
    #[inline(always)]
    pub const fn budget(&self) -> &JsonValueBudget<R, Q> {
        &self.budget
    }

    /// Consumes this tracker and returns its accumulated budget state.
    ///
    /// # Returns
    ///
    /// The owned budget, including all charges accumulated by this tracker.
    #[must_use]
    #[inline(always)]
    pub fn into_budget(self) -> JsonValueBudget<R, Q> {
        self.budget
    }

    /// Returns the owned budget for caller-managed accounting.
    ///
    /// # Returns
    ///
    /// A mutable reference to the accumulated budget state.
    #[must_use]
    #[inline(always)]
    pub fn budget_mut(&mut self) -> &mut JsonValueBudget<R, Q> {
        &mut self.budget
    }

    /// Checks applicable value limits for the materialized JSON tree.
    ///
    /// When any value limit is enabled, the walk checks applicable point
    /// limits and configured cumulative quotas. Cumulative usage is produced
    /// only for dimensions with a configured cumulative quota; for example,
    /// with only `max_depth` configured, `used_nodes()` remains `None`. A
    /// successful walk commits its transaction to this tracker. Cumulative
    /// usage depends on which cumulative dimensions are configured; a
    /// successful call does not necessarily charge every node or payload.
    /// With no value limits, the underlying reader returns success
    /// immediately without traversing or measuring the tree, and this tracker
    /// commits the empty transaction.
    ///
    /// # Parameters
    ///
    /// * `value` - JSON tree checked against the configured value limits.
    ///
    /// # Returns
    ///
    /// `Ok(())` when all applicable checks succeed and this tracker commits
    /// its transaction, including an empty transaction when no value limits
    /// are configured.
    ///
    /// # Errors
    ///
    /// Returns the first measured budget rejection encountered while
    /// checking the tree. The transaction is committed only after all checks
    /// succeed.
    pub fn account(&mut self, value: &Value) -> Result<(), MeasuredBudgetError<R, Q>> {
        let mut transaction = self.budget.transaction();
        let result = JsonTreeReader::new(&mut transaction).account(value);
        match result {
            Ok(()) => transaction.commit(),
            Err(error) => Err(error),
        }
    }

    /// Restores the owned budget to its original configured state.
    ///
    /// This clears accumulated charges and makes the tracker ready for a new
    /// independent accounting run.
    ///
    /// Resetting does not change the configured limits or resource identities;
    /// it only discards usage accumulated since construction or the previous
    /// reset.
    #[inline(always)]
    pub fn reset(&mut self) {
        self.budget.reset();
    }
}
