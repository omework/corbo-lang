//! A comparison proves a relation on the path where it holds. Live index
//! selections keep that evidence about the evaluated value even if its
//! original variable is overwritten. No earlier instructions are consulted.
use super::access::guard_error;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum FactValue {
    Current(AddressId),
    Frozen(SelectionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Fact {
    Distinct(FactValue, FactValue),
    /// Reject one possible order for a pair of current integer values.
    /// Together with Distinct this represents all six comparison operators.
    NotLess(AddressId, AddressId),
    /// Until the address is written, its value is the one used by this selection.
    Evaluated(SelectionId, AddressId),
}

impl Fact {
    fn distinct(a: FactValue, b: FactValue) -> Self {
        Self::Distinct(a.min(b), a.max(b))
    }

    fn involves(self, value: FactValue) -> bool {
        match self {
            Self::Distinct(a, b) => a == value || b == value,
            Self::NotLess(a, b) => value == FactValue::Current(a) || value == FactValue::Current(b),
            Self::Evaluated(id, address) => {
                value == FactValue::Frozen(id) || value == FactValue::Current(address)
            }
        }
    }

    fn other(self, value: FactValue) -> Option<FactValue> {
        match self {
            Self::Distinct(a, b) if a == value => Some(b),
            Self::Distinct(a, b) if b == value => Some(a),
            _ => None,
        }
    }
}

impl EvolvingScopeState {
    fn set_fact(&mut self, fact: Fact, when: GuardId) -> Result<(), GuardError> {
        let old = if self.guards.is_false(when)? {
            self.facts.remove(&fact)
        } else {
            self.facts.insert(fact, when)
        };
        self.note_edit(Edit::Fact(fact, old));
        Ok(())
    }

    fn distinguish(&mut self, a: FactValue, b: FactValue, when: GuardId) -> Result<(), GuardError> {
        if a == b || self.guards.is_false(when)? {
            return Ok(());
        }
        self.record(Fact::distinct(a, b), when)
    }

    fn record(&mut self, fact: Fact, when: GuardId) -> Result<(), GuardError> {
        let previous = self
            .facts
            .get(&fact)
            .copied()
            .unwrap_or(self.guards.falsehood());
        let next = self.guards.or(previous, when)?;
        self.set_fact(fact, next)
    }

    /// Attach only the relations of this operand to its saved evaluation.
    /// Two different selection IDs alone never establish an inequality.
    pub(super) fn freeze_index(
        &mut self,
        value: AddressId,
        id: SelectionId,
        when: GuardId,
    ) -> Result<(), GuardError> {
        self.record(Fact::Evaluated(id, value), when)?;
        let relations = self
            .facts
            .iter()
            .filter_map(|(&fact, &guard)| Some((fact.other(FactValue::Current(value))?, guard)))
            .collect::<Vec<_>>();
        for (other, guard) in relations {
            let under = self.guards.and(guard, when)?;
            self.distinguish(FactValue::Frozen(id), other, under)?;
        }
        Ok(())
    }

    pub(super) fn distinct_on(
        &mut self,
        a: Component,
        b: Component,
        when: GuardId,
    ) -> Result<bool, GuardError> {
        let (Component::Selected(a), Component::Selected(b)) = (a, b) else {
            return Ok(false);
        };
        let key = Fact::distinct(FactValue::Frozen(a), FactValue::Frozen(b));
        match self.facts.get(&key) {
            Some(&guard) => self.guards.implies(when, guard),
            None => Ok(false),
        }
    }

    /// Writes and exits kill only the affected paths. A missing value means
    /// unknown side effects on current storage, never on a frozen coordinate.
    pub(super) fn forget_facts(&mut self, value: Option<FactValue>) -> Result<(), GuardError> {
        if self.facts.is_empty() {
            return Ok(());
        }
        let affected = self
            .facts
            .iter()
            .filter(|(fact, _)| match value {
                Some(v) => fact.involves(v),
                None => !matches!(
                    fact,
                    Fact::Distinct(FactValue::Frozen(_), FactValue::Frozen(_))
                ),
            })
            .map(|(&fact, &guard)| (fact, guard))
            .collect::<Vec<_>>();
        let keep = self.guards.not(self.reachable())?;
        for (fact, guard) in affected {
            let remaining = self.guards.and(guard, keep)?;
            if remaining != guard {
                self.set_fact(fact, remaining)?;
            }
        }
        Ok(())
    }

    pub(in crate::ownership) fn enter_loop_facts(&mut self) -> Result<(), GuardError> {
        self.forget_facts(None)
    }

    /// The first index may already have been evaluated before the test.
    /// Only selections still equal to a compared operand inherit the proof.
    fn compare_indices(
        &mut self,
        a: AddressId,
        b: AddressId,
        when: GuardId,
    ) -> Result<(), GuardError> {
        if a == b {
            return Ok(());
        }
        self.distinguish(FactValue::Current(a), FactValue::Current(b), when)?;
        let saved = self
            .facts
            .iter()
            .filter_map(|(&fact, &guard)| match fact {
                Fact::Evaluated(id, v) if v == a => Some((id, b, guard)),
                Fact::Evaluated(id, v) if v == b => Some((id, a, guard)),
                _ => None,
            })
            .collect::<Vec<_>>();
        for (id, other, guard) in saved {
            let active = self.guards.and(guard, when)?;
            self.distinguish(FactValue::Frozen(id), FactValue::Current(other), active)?;
        }
        Ok(())
    }

    /// Refine the fresh result with facts that hold on this path. If an
    /// ordering is excluded, the other two remain possible. If both others
    /// are excluded, that ordering is forced. No transitive search is needed.
    fn ordered_result(
        &mut self,
        a: AddressId,
        b: AddressId,
        active: GuardId,
        fresh: GuardId,
        (order, positive): (std::cmp::Ordering, bool),
    ) -> Result<GuardId, GuardError> {
        use std::cmp::Ordering;
        if a == b {
            return Ok(if (order == Ordering::Equal) == positive {
                self.guards.truth()
            } else {
                self.guards.falsehood()
            });
        }
        let less = Fact::NotLess(a, b);
        let equal = Fact::distinct(FactValue::Current(a), FactValue::Current(b));
        let greater = Fact::NotLess(b, a);
        let (target, other, last) = match order {
            Ordering::Less => (less, equal, greater),
            Ordering::Equal => (equal, less, greater),
            Ordering::Greater => (greater, equal, less),
        };
        let [excluded, x, y] = [target, other, last].map(|key| {
            self.facts
                .get(&key)
                .copied()
                .unwrap_or(self.guards.falsehood())
        });
        let forced = self.guards.and(x, y)?;
        let unknown = if positive {
            fresh
        } else {
            self.guards.not(fresh)?
        };
        let possible = self.guards.not(excluded)?;
        let chosen = self.guards.and(possible, unknown)?;
        let chosen = self.guards.or(forced, chosen)?;
        let opposite = self.guards.not(chosen)?;
        let yes = self.guards.and(active, chosen)?;
        let no = self.guards.and(active, opposite)?;
        for (fact, guard) in [(target, no), (other, yes), (last, yes)] {
            if fact == equal {
                self.compare_indices(a, b, guard)?;
            } else {
                self.record(fact, guard)?;
            }
        }
        Ok(if positive { chosen } else { opposite })
    }

    pub(super) fn comparison_facts(
        &mut self,
        left: &EvolvingAction,
        right: &EvolvingAction,
        boolean: &mut ConditionalFact<Option<GuardId>>,
        comparison: (std::cmp::Ordering, bool),
    ) -> Result<(), ValidationError> {
        let when = self
            .guards
            .and(left.when, right.when)
            .map_err(guard_error)?;
        for (under, predicate) in boolean
            .clone()
            .guarded_values(&mut self.guards, when)
            .map_err(guard_error)?
        {
            let Some(fresh) = *predicate else { continue };
            let active = under;
            for (active, a) in left
                .region
                .guarded_values(&mut self.guards, active)
                .map_err(guard_error)?
            {
                for (active, b) in right
                    .region
                    .guarded_values(&mut self.guards, active)
                    .map_err(guard_error)?
                {
                    if let (Some(a), Some(b)) = (*a, *b) {
                        let result = self
                            .ordered_result(a, b, active, fresh, comparison)
                            .map_err(guard_error)?;
                        *boolean = ConditionalFact::select(
                            &self.guards,
                            active,
                            &ConditionalFact::known(Some(result)),
                            boolean,
                        )
                        .map_err(guard_error)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ast::NodeId,
        types::{Type, TypeTable},
    };

    #[test]
    fn guarantee_order_exclusions_apply_only_until_a_write() {
        use std::cmp::Ordering::*;
        let mut state = EvolvingScopeState::new(&SymbolTable::new());
        let mut ids = OwnershipIdentities::new();
        let ty = TypeTable::new()
            .intern(Type::Builtin(crate::ast::BuiltinTypeKind::Usize))
            .unwrap();
        let a = ids.fresh_address(ty);
        let b = ids.fresh_address(ty);
        let entry = state.guards.truth();
        let first = state.guards.new_predicate();
        let less = state
            .ordered_result(a, b, entry, first, (Less, true))
            .unwrap();
        state.set_reachable(less).unwrap();
        let second = state.guards.new_predicate();
        let equal = state
            .ordered_result(b, a, less, second, (Equal, true))
            .unwrap();
        let impossible = state.guards.and(less, equal).unwrap();
        assert!(state.guards.is_false(impossible).unwrap());
        state.forget_facts(Some(FactValue::Current(a))).unwrap();
        let fresh = state.guards.new_predicate();
        let new_equal = state
            .ordered_result(a, b, less, fresh, (Equal, true))
            .unwrap();
        let possible = state.guards.and(less, new_equal).unwrap();
        assert!(!state.guards.is_false(possible).unwrap());
    }

    #[test]
    fn guarded_facts_survive_rollback_and_only_frozen_indices_survive_unknown_writes() {
        let mut state = EvolvingScopeState::new(&SymbolTable::new());
        let mut ids = OwnershipIdentities::new();
        let ty = TypeTable::new()
            .intern(Type::Builtin(crate::ast::BuiltinTypeKind::Usize))
            .unwrap();
        let a = ids.fresh_address(ty);
        let b = ids.fresh_address(ty);
        let first = ids.fresh_selection(NodeId::new(1));
        let second = ids.fresh_selection(NodeId::new(2));
        let unknown = ids.fresh_selection(NodeId::new(3));
        let always = state.guards.truth();
        let branch = state.guards.new_predicate();
        let x = Component::Selected(first);
        let y = Component::Selected(second);

        state.freeze_index(a, first, always).unwrap();
        state.compare_indices(b, a, branch).unwrap();
        let before = state.facts.clone();
        let aborted: Result<(), ValidationError> = state.transaction(|state| {
            state.freeze_index(b, second, always).unwrap();
            state.forget_facts(Some(FactValue::Current(a))).unwrap();
            Err(ValidationError::UnresolvedExit)
        });
        assert!(aborted.is_err());
        assert_eq!(before, state.facts);

        state.freeze_index(b, second, always).unwrap();
        assert!(state.distinct_on(x, y, branch).unwrap());
        assert!(!state.distinct_on(y, x, always).unwrap());
        state.forget_facts(None).unwrap();
        state.freeze_index(b, unknown, always).unwrap();
        assert!(state.distinct_on(y, x, branch).unwrap());
        assert!(
            !state
                .distinct_on(x, Component::Selected(unknown), branch)
                .unwrap()
        );
        state.forget_facts(Some(FactValue::Frozen(first))).unwrap();
        assert!(!state.distinct_on(x, y, branch).unwrap());
    }
}
