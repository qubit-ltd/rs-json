// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================
//! Implements non-recursive, read-only JSON tree processing.

use qubit_budget::MeasuredBudgetError;
use qubit_budget::ResourceQuantity;
use qubit_budget::json::JsonMeasurement;
use qubit_budget::json::JsonValueTransaction;
use serde_json::Value;

use super::JsonTreeContext;
use super::JsonTreeLocation;
use super::JsonTreeProcessError;
use super::JsonTreeVisitor;
use super::internal::ChildCursor;
use super::internal::NoopVisitor;
use super::internal::ReadFrame;
use super::internal::ReadFrameState;
use crate::value::internal::json_value_measurement;

/// Processes JSON values while borrowing one staged JSON value transaction.
///
/// # Type Parameters
///
/// * `R` - Resource identity tracked by the borrowed transaction.
/// * `Q` - Quantity representation used for resource accounting.
///
/// # Examples
///
/// ```
/// use qubit_budget::json::{JsonResource, JsonValueBudget, JsonValueLimits};
/// use qubit_json::value::traverse::{
///     JsonTreeContext, JsonTreeReader, JsonTreeVisitor,
/// };
/// use serde_json::Value;
///
/// struct Visitor;
/// impl JsonTreeVisitor for Visitor {
///     type Error = std::convert::Infallible;
///
///     fn enter(
///         &mut self,
///         _: &Value,
///         _: JsonTreeContext<'_>,
///     ) -> Result<(), Self::Error> {
///         Ok(())
///     }
/// }
///
/// let mut budget = JsonValueBudget::new(
///     JsonValueLimits::<JsonResource, usize>::default(),
/// );
/// let mut transaction = budget.transaction();
/// let mut reader = JsonTreeReader::new(&mut transaction);
/// assert!(reader.process(&Value::Null, &mut Visitor).is_ok());
/// ```
pub struct JsonTreeReader<'transaction, 'budget, R, Q>
where
    Q: ResourceQuantity,
{
    /// Transaction receiving staged node and payload charges.
    transaction: &'transaction mut JsonValueTransaction<'budget, R, Q>,
    /// Whether any admission check can reject this traversal.
    enforce_limits: bool,
}

impl<'transaction, 'budget, R, Q> JsonTreeReader<'transaction, 'budget, R, Q>
where
    R: Clone,
    Q: ResourceQuantity,
{
    /// Creates a reader borrowing the supplied JSON value transaction.
    ///
    /// # Parameters
    ///
    /// * `transaction` - Transaction receiving node and payload charges.
    ///
    /// # Returns
    ///
    /// A reader borrowing `transaction` for its lifetime.
    #[inline(always)]
    #[must_use]
    pub fn new(transaction: &'transaction mut JsonValueTransaction<'budget, R, Q>) -> Self {
        let enforce_limits = transaction.has_limits();
        Self {
            transaction,
            enforce_limits,
        }
    }

    /// Processes every node in depth-first order without Rust recursion.
    /// When any value limit is enabled, each node is checked against the
    /// applicable point limits and configured cumulative quotas, and its
    /// measured use is staged before its `enter` callback. Cumulative usage
    /// is produced only for dimensions with a configured cumulative quota;
    /// for example, a transaction configured only with `max_depth` keeps
    /// `used_nodes() == None`. With unlimited limits, callbacks still run in
    /// the same order, but budget admission and measurement are skipped.
    ///
    /// # Type Parameters
    ///
    /// * `V` - Visitor receiving callbacks for visited nodes.
    ///
    /// # Parameters
    ///
    /// * `value` - Root JSON value to process.
    /// * `visitor` - Visitor invoked for visited nodes.
    ///
    /// # Returns
    ///
    /// `Ok(())` after the complete tree is processed.
    ///
    /// # Errors
    ///
    /// Returns [`JsonTreeProcessError::Budget`] when resource admission fails,
    /// or [`JsonTreeProcessError::Visitor`] when the visitor rejects a node.
    /// Either error stops traversal immediately: remaining callbacks are not
    /// invoked, and a node may not receive a matching `leave` callback. Any
    /// visitor state or external side effects are the caller's responsibility
    /// and are not undone. This method neither commits nor rolls back the
    /// borrowed transaction. A visitor error leaves prior charges staged in
    /// that transaction; a budget error rejects the transaction so it cannot
    /// be committed. Drop the transaction after an error and rebuild visitors
    /// that require balanced callbacks or clean state.
    pub fn process<V>(&mut self, value: &Value, visitor: &mut V) -> Result<(), JsonTreeProcessError<R, Q, V::Error>>
    where
        V: JsonTreeVisitor,
    {
        let mut pending = vec![ReadFrame::enter(
            value,
            JsonTreeContext {
                depth: 1,
                location: JsonTreeLocation::Root,
            },
        )];
        while let Some(frame) = pending.last_mut() {
            match &mut frame.state {
                ReadFrameState::Enter => {
                    let value = frame.value;
                    let context = frame.context;
                    if self.enforce_limits {
                        if let JsonTreeLocation::ObjectValue { key } = context.location {
                            self.transaction.try_admit(JsonMeasurement::Key { bytes: key.len() })?;
                        }
                        self.admit(value, context.depth)?;
                    }
                    visitor.enter(value, context).map_err(JsonTreeProcessError::Visitor)?;
                    frame.state = ReadFrameState::Children(ChildCursor::new(value, context.depth));
                }
                ReadFrameState::Children(cursor) => {
                    if let Some((value, location, depth)) = cursor.next() {
                        pending.push(ReadFrame::enter(value, JsonTreeContext { depth, location }));
                    } else {
                        frame.state = ReadFrameState::Leave;
                    }
                }
                ReadFrameState::Leave => {
                    let frame = pending.pop().expect("read frame exists");
                    visitor
                        .leave(frame.value, frame.context)
                        .map_err(JsonTreeProcessError::Visitor)?;
                }
            }
        }
        Ok(())
    }

    /// Checks applicable value limits without invoking a domain visitor.
    ///
    /// When any value limit is enabled, this checks applicable point limits
    /// and configured cumulative quotas, staging measured use in the borrowed
    /// transaction. Cumulative usage is produced only for dimensions with a
    /// configured cumulative quota; for example, a transaction configured
    /// only with `max_depth` keeps `used_nodes() == None`. The caller decides
    /// whether to commit the transaction after any surrounding work succeeds.
    /// With no value limits configured, this returns `Ok(())` without
    /// traversing or measuring the tree, so success does not mean it was
    /// accounted.
    ///
    /// # Parameters
    ///
    /// * `value` - Root JSON value to check when the transaction has any
    ///   configured value limit.
    ///
    /// # Returns
    ///
    /// `Ok(())` after applicable checks and configured cumulative usage have
    /// been staged when value limits are configured, or immediately without
    /// traversal when none are configured. The caller commits the transaction.
    ///
    /// # Errors
    ///
    /// Returns the first measured budget rejection encountered during a
    /// finite-limit traversal.
    pub fn account(&mut self, value: &Value) -> Result<(), MeasuredBudgetError<R, Q>> {
        if !self.enforce_limits {
            return Ok(());
        }
        match self.process(value, &mut NoopVisitor) {
            Ok(()) => Ok(()),
            Err(JsonTreeProcessError::Budget(error)) => Err(error),
            Err(JsonTreeProcessError::Visitor(error)) => match error {},
        }
    }

    /// Admits one node before any visitor callback.
    ///
    /// # Parameters
    ///
    /// * `value` - JSON node whose resource use is measured.
    /// * `depth` - Root-inclusive depth used by the measurement.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` after staging the node's measured resource use in the
    /// borrowed transaction.
    ///
    /// # Errors
    ///
    /// Returns a measured budget error when the transaction cannot admit the
    /// node within its configured resource limits.
    fn admit(&mut self, value: &Value, depth: usize) -> Result<(), MeasuredBudgetError<R, Q>> {
        self.transaction.try_admit(json_value_measurement(value, depth))
    }
}
