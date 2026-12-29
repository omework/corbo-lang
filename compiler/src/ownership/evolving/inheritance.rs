//! One guarded set per masked predecessor. A peer can delay restitution
//! without acquiring the target or becoming a second owner of its contents.
use super::access::{guard_error, invalid};
use super::*;

impl EvolvingScopeState {
    pub(super) fn mask_members(&self, position: &OwnershipPosition) -> HashSet<AddressId> {
        if !self.has_inheritance {
            return HashSet::new();
        }
        self.frames
            .iter()
            .filter_map(|frame| frame.index.masks.get(position))
            .flatten()
            .copied()
            .collect()
    }

    fn set_constraint(
        &mut self,
        p: &OwnershipPosition,
        field: StructuralField,
        value: bool,
    ) -> Result<(), ValidationError> {
        if matches!(field, StructuralField::ScopeLimit(_)) {
            self.has_limits = true;
        }
        self.update_structural(
            p.clone(),
            field,
            ConditionalFact::known(StructuralValue::Flag(value)),
        )
        .map_err(invalid)
    }

    pub(super) fn join_mask(
        &mut self,
        target: &OwnershipPosition,
        descriptor: &OwnershipPosition,
    ) -> Result<(), ValidationError> {
        self.has_inheritance = true;
        let id = descriptor.address;
        self.set_constraint(target, StructuralField::MaskMember(id), true)?;
        self.set_constraint(
            descriptor,
            StructuralField::InheritedMask(Box::new(target.clone()), id),
            true,
        )?;
        let limit = self
            .owner_activation(target.owner)
            .ok_or_else(|| ValidationError::DanglingTarget(target.clone()))?;
        self.set_constraint(descriptor, StructuralField::ScopeLimit(limit), true)
    }

    pub(super) fn release_inherited_masks(
        &mut self,
        position: &OwnershipPosition,
    ) -> Result<(), ValidationError> {
        if !self.has_inheritance {
            return Ok(());
        }
        let when = self.reachable();
        for field in self.structural_fields(position) {
            let StructuralField::InheritedMask(ref target, id) = field else {
                continue;
            };
            let held = self
                .structural_flag(position, field.clone())
                .map_err(invalid)?;
            let under = self.guards.and(when, held).map_err(guard_error)?;
            if self.guards.is_false(under).map_err(guard_error)? {
                continue;
            }
            self.set_reachable(under).map_err(invalid)?;
            self.set_constraint(target, StructuralField::MaskMember(id), false)?;
            self.set_constraint(position, field, false)?;
        }
        self.set_reachable(when).map_err(invalid)
    }

    pub(super) fn release_access(
        &mut self,
        holder: &OwnershipPosition,
        restored: &OwnershipPosition,
    ) -> Result<(), ValidationError> {
        if !self.has_inheritance {
            return Ok(());
        }
        let when = self.reachable();
        for field in self.structural_fields(holder) {
            let StructuralField::AccessMask(ref descriptor, ref target, id) = field else {
                continue;
            };
            if **target != *restored {
                continue;
            }
            let held = self
                .structural_flag(holder, field.clone())
                .map_err(invalid)?;
            let active = self.guards.and(when, held).map_err(guard_error)?;
            if self.guards.is_false(active).map_err(guard_error)? {
                continue;
            }
            self.set_reachable(active).map_err(invalid)?;
            self.set_constraint(descriptor, StructuralField::MaskMember(id), false)?;
            self.set_constraint(holder, field, false)?;
        }
        self.set_reachable(when).map_err(invalid)
    }

    fn predecessors_of(
        &mut self,
        position: &OwnershipPosition,
        when: GuardId,
    ) -> Result<Vec<(GuardId, OwnershipPosition)>, ValidationError> {
        let mut owners = vec![];
        for (under, value) in self
            .structural(position, StructuralField::Region)
            .guarded_values(&mut self.guards, when)
            .map_err(guard_error)?
        {
            let StructuralValue::Region(Some(region)) = value else {
                return Err(ValidationError::DanglingTarget(position.clone()));
            };
            let stack = self
                .stack(region)
                .ok_or_else(|| ValidationError::DanglingTarget(position.clone()))?;
            let below = self
                .stacks
                .member_predecessor(&mut self.guards, stack, position, under)
                .map_err(|e| invalid(e.into()))?;
            for (at, owner) in below
                .guarded_values(&mut self.guards, under)
                .map_err(guard_error)?
            {
                if let ConditionalTop::Owner(owner) = owner {
                    owners.push((at, owner.clone()));
                }
            }
        }
        Ok(owners)
    }
}

impl Engine<'_> {
    /// Argument evaluation already pushed the short-lived call acquisition.
    /// Its predecessor, rather than the formal, supplies persistent restrictions.
    pub(in crate::ownership) fn inherit_constraints(
        &self,
        state: &mut EvolvingScopeState,
        input: &ConditionalFact<Option<Operand>>,
        output: &Place,
        entry: Option<&EntryResources>,
        verify: bool,
    ) -> Result<(), ValidationError> {
        state.has_inheritance = true;
        state.transaction(|state| {
            let reach = state.reachable();
            for (guard, result) in self.binding_positions(state, output)? {
                for (under, operand) in input
                    .guarded_values(&mut state.guards, guard)
                    .map_err(guard_error)?
                {
                    let Some(Operand::Owned(region)) = operand else {
                        continue;
                    };
                    state.set_reachable(under).map_err(invalid)?;
                    let formal = self.resolve_evolving(state, region, false)?;
                    for (live, source) in formal
                        .guarded_values(&mut state.guards, under)
                        .map_err(guard_error)?
                    {
                        let source = source
                            .as_ref()
                            .ok_or(ValidationError::InvalidAddressOrigin)?;
                        for (at, original) in state.predecessors_of(source, live)? {
                            state.set_reachable(at).map_err(invalid)?;
                            if let Some(origin) =
                                entry.and_then(|e| e.input_position_origin(self.ids, &original))
                            {
                                // A read formal's restriction lasts only for this body.
                                // Its actual persistent read status is applied by its caller.
                                state.set_constraint(
                                    &result,
                                    StructuralField::InheritedInput(origin.parameter),
                                    true,
                                )?;
                            } else {
                                let read = state
                                    .position_read_when(&original, self.ids, self.types)
                                    .map_err(invalid)?;
                                let mut facts = state
                                    .position(&result)
                                    .ok_or_else(|| ValidationError::DanglingTarget(result.clone()))?
                                    .clone();
                                facts.read =
                                    state.guards.or(facts.read, read).map_err(guard_error)?;
                                state
                                    .update_position(result.clone(), facts)
                                    .map_err(invalid)?;
                            }
                            self.inherit_locations(state, source, &result, at, verify)?;
                            self.inherit_contents(state, source, &original, &result, entry, at)?;
                        }
                    }
                }
            }
            state.set_reachable(reach).map_err(invalid)
        })
    }

    fn inherit_contents(
        &self,
        state: &mut EvolvingScopeState,
        formal: &OwnershipPosition,
        original: &OwnershipPosition,
        result: &OwnershipPosition,
        entry: Option<&EntryResources>,
        when: GuardId,
    ) -> Result<(), ValidationError> {
        // Nested resources moved with the formal. The root alone has the
        // extra temporary call layer, which must never become a dependency.
        let mut pending = vec![(when, formal.clone())];
        while let Some((under, p)) = pending.pop() {
            let holder = if &p == formal { original } else { &p };
            for (at, target) in state.predecessors_of(holder, under)? {
                state.set_reachable(at).map_err(invalid)?;
                if let Some(index) =
                    entry.and_then(|e| e.shadows.iter().position(|v| v.owner == target.owner))
                {
                    state.set_constraint(result, StructuralField::InheritedInput(index), true)?;
                } else {
                    state.join_mask(&target, result)?;
                }
            }
            for field in state.structural_fields(&p) {
                if !matches!(
                    field,
                    StructuralField::InheritedMask(..)
                        | StructuralField::ScopeLimit(_)
                        | StructuralField::InheritedInput(_)
                ) {
                    continue;
                }
                let held = state.structural_flag(&p, field.clone()).map_err(invalid)?;
                let at = state.guards.and(under, held).map_err(guard_error)?;
                if state.guards.is_false(at).map_err(guard_error)? {
                    continue;
                }
                state.set_reachable(at).map_err(invalid)?;
                if let StructuralField::InheritedMask(target, _) = field {
                    state.join_mask(&target, result)?;
                } else {
                    state.set_constraint(result, field, true)?;
                }
            }
            state.enqueue_contents(&p, under, &mut pending)?;
        }
        state.set_reachable(when).map_err(invalid)
    }
}

impl Engine<'_> {
    /// The argument receipt is relabelled on call entry and disappears on
    /// return. Save the actual descriptor below it while the receipt is live.
    pub(in crate::ownership) fn projection_descriptors(
        &self,
        state: &mut EvolvingScopeState,
        input: &Place,
        field: Component,
    ) -> Result<Vec<(GuardId, OwnershipPosition)>, ValidationError> {
        let mut descriptors = vec![];
        for (at, receiver) in self.binding_positions(state, input)? {
            let mut binding = receiver.clone();
            binding.path.push(field);
            let location = state
                .structural(&binding, StructuralField::Location)
                .predicate(&mut state.guards, |v| {
                    matches!(v, StructuralValue::Storage(Some(_)))
                })
                .map_err(guard_error)?;
            let active = state.guards.and(at, location).map_err(guard_error)?;
            if state.guards.is_false(active).map_err(guard_error)? {
                continue;
            }
            let mut covered = state.guards.falsehood();
            for (g, p) in state.predecessors_of(&receiver, active)? {
                covered = state.guards.or(covered, g).map_err(guard_error)?;
                descriptors.push((g, p));
            }
            if !state.guards.implies(active, covered).map_err(guard_error)? {
                return Err(ValidationError::InvalidAddressOrigin);
            }
        }
        Ok(descriptors)
    }

    /// The descriptor must remain unavailable until the projection is
    /// restituted, including across nested calls on the projected value.
    pub(in crate::ownership) fn protect_projected_result(
        &self,
        state: &mut EvolvingScopeState,
        descriptors: &[(GuardId, OwnershipPosition)],
        positions: &ConditionalFact<Option<OwnershipPosition>>,
        when: GuardId,
    ) -> Result<(), ValidationError> {
        let saved = state.reachable();
        for (under, descriptor) in descriptors {
            let active = state.guards.and(*under, when).map_err(guard_error)?;
            if state.guards.is_false(active).map_err(guard_error)? {
                continue;
            }
            state.has_inheritance = true;
            for (live, holder) in positions
                .guarded_values(&mut state.guards, active)
                .map_err(guard_error)?
            {
                let p = holder
                    .as_ref()
                    .ok_or(ValidationError::InvalidAddressOrigin)?;
                let mut covered = state.guards.falsehood();
                for (g, target) in state.predecessors_of(p, live)? {
                    state.set_reachable(g).map_err(invalid)?;
                    state.set_constraint(
                        descriptor,
                        StructuralField::MaskMember(p.address),
                        true,
                    )?;
                    state.set_constraint(
                        p,
                        StructuralField::AccessMask(
                            Box::new(descriptor.clone()),
                            Box::new(target),
                            p.address,
                        ),
                        true,
                    )?;
                    covered = state.guards.or(covered, g).map_err(guard_error)?;
                }
                if !state.guards.implies(live, covered).map_err(guard_error)? {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
            }
        }
        state.set_reachable(saved).map_err(invalid)
    }
}
