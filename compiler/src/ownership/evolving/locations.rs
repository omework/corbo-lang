//! Location duplication preserves a guarded link to a real acquisition.
//! The address is metadata only. Opening it still goes through the normal
//! position transfer, with its availability, type and restitution checks.
use super::access::{guard_error, invalid};
use super::*;
use crate::types::{Type, TypeId};

impl Engine<'_> {
    fn position_type(
        &self,
        state: &mut EvolvingScopeState,
        p: &OwnershipPosition,
        at: GuardId,
    ) -> Result<TypeId, ValidationError> {
        let storage = self.evolving_storage(state, &ConditionalFact::known(Some(p.clone())), at)?;
        self.evolving_storage_type(state, &storage, at)
    }

    /// Follow the address identity across relabelling. Do not recover
    /// ownership from a numerical pointer or invent an external target.
    pub(super) fn location_owners(
        &self,
        state: &mut EvolvingScopeState,
        p: &OwnershipPosition,
        at: GuardId,
    ) -> Result<Vec<(GuardId, OwnershipPosition)>, ValidationError> {
        let mut owners = vec![];
        for (under, value) in state
            .structural(p, StructuralField::Location)
            .guarded_values(&mut state.guards, at)
            .map_err(guard_error)?
        {
            let StructuralValue::Storage(Some(address)) = value else {
                continue;
            };
            let stack = state
                .stack(&StackRegion::whole(*address))
                .ok_or(ValidationError::InvalidAddressOrigin)?;
            let top = state
                .stacks
                .top(&mut state.guards, stack)
                .map_err(|e| invalid(e.into()))?;
            for (active, owner) in top
                .guarded_values(&mut state.guards, under)
                .map_err(guard_error)?
            {
                let ConditionalTop::Owner(owner) = owner else {
                    return Err(ValidationError::InvalidAddressOrigin);
                };
                owners.push((active, owner.clone()));
            }
        }
        Ok(owners)
    }

    /// A duplicate may only come from the unique matching typed location
    /// reachable through the formal. For construction, compare the initializer
    /// with that same path. Reject ambiguous or incomplete branch coverage.
    fn copy_location(
        &self,
        state: &mut EvolvingScopeState,
        from: &OwnershipPosition,
        to: &OwnershipPosition,
        ty: TypeId,
        when: GuardId,
        verify: bool,
    ) -> Result<(), ValidationError> {
        let mut pending = vec![(when, from.clone())];
        let mut covered = state.guards.falsehood();
        let mut seen = std::collections::HashSet::new();
        while let Some((at, p)) = pending.pop() {
            if !seen.insert((at, p.clone())) {
                return Err(ValidationError::InvalidAddressOrigin);
            }
            let source_ty = self.position_type(state, &p, at)?;
            if matches!(self.types.get(source_ty), Some(Type::UnsafeAddress(_))) {
                let mut targets = self.location_owners(state, &p, at)?;
                for member in state.resource_memberships(&p) {
                    for (live, v) in member
                        .guarded_values(&mut state.guards, at)
                        .map_err(guard_error)?
                    {
                        if let Some(v) = v {
                            targets.push((live, v.clone()));
                        }
                    }
                }
                for (active, member) in targets {
                    if source_ty != ty {
                        pending.push((active, member));
                        continue;
                    }
                    let overlap = state.guards.and(covered, active).map_err(guard_error)?;
                    if !state.guards.is_false(overlap).map_err(guard_error)? {
                        return Err(ValidationError::InvalidAddressOrigin);
                    }
                    let storage = state.structural(&member, StructuralField::Storage);
                    for (live, value) in storage
                        .guarded_values(&mut state.guards, active)
                        .map_err(guard_error)?
                    {
                        let StructuralValue::Storage(Some(address)) = value else {
                            return Err(ValidationError::InvalidAddressOrigin);
                        };
                        if !matches!(self.types.get(ty),Some(Type::UnsafeAddress(target)) if self.ids.address(*address).is_some_and(|a| a.ty == *target))
                        {
                            return Err(ValidationError::InvalidAddressOrigin);
                        }
                        if verify {
                            let equal = state
                                .structural(to, StructuralField::Location)
                                .predicate(&mut state.guards, |v| v == value)
                                .map_err(guard_error)?;
                            if !state.guards.implies(live, equal).map_err(guard_error)? {
                                return Err(ValidationError::InvalidAddressOrigin);
                            }
                        } else {
                            state.set_reachable(live).map_err(invalid)?;
                            state
                                .update_structural(
                                    to.clone(),
                                    StructuralField::Location,
                                    ConditionalFact::known(value.clone()),
                                )
                                .map_err(invalid)?;
                        }
                        covered = state.guards.or(covered, live).map_err(guard_error)?;
                    }
                }
            } else {
                for c in state.child_fields(&p) {
                    if !matches!(c, Component::Field(_)) {
                        continue;
                    }
                    let present = state.relevant_child_when(&p, c).map_err(invalid)?;
                    let live = state.guards.and(at, present).map_err(guard_error)?;
                    if state.guards.is_false(live).map_err(guard_error)? {
                        continue;
                    }
                    let mut child = p.clone();
                    child.path.push(c);
                    if matches!(
                        self.types.get(self.position_type(state, &child, live)?),
                        Some(Type::UnsafeAddress(_))
                    ) {
                        pending.push((live, child));
                    }
                }
            }
        }
        if !state.guards.implies(when, covered).map_err(guard_error)? {
            return Err(ValidationError::InvalidAddressOrigin);
        }
        state.set_reachable(when).map_err(invalid)
    }

    pub(super) fn inherit_locations(
        &self,
        state: &mut EvolvingScopeState,
        source: &OwnershipPosition,
        result: &OwnershipPosition,
        when: GuardId,
        verify: bool,
    ) -> Result<(), ValidationError> {
        for c in state.child_fields(result) {
            if !matches!(c, Component::Field(_)) {
                continue;
            }
            let mut field = result.clone();
            field.path.push(c);
            let ty = self.position_type(state, &field, when)?;
            if matches!(self.types.get(ty), Some(Type::UnsafeAddress(_))) {
                self.copy_location(state, source, &field, ty, when, verify)?;
            }
        }
        Ok(())
    }

    pub(super) fn duplicate_location(
        &self,
        state: &mut EvolvingScopeState,
        source: &Place,
        output: SlotId,
        ty: TypeId,
    ) -> Result<(), ValidationError> {
        let when = state.reachable();
        for (at, p) in self.binding_positions(state, source)? {
            if self.position_type(state, &p, at)? != ty {
                continue;
            }
            state.set_reachable(at).map_err(invalid)?;
            for (live, q) in self.binding_positions(state, &Place::whole(output))? {
                self.copy_location(state, &p, &q, ty, live, false)?;
            }
        }
        state.set_reachable(when).map_err(invalid)
    }
}
