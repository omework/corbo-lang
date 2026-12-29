//! CORE-07 constrains the contents installed in a struct, independently
//! of the expression or call that produced them.
use super::access::{guard_error, invalid};
use super::*;
use crate::symbol::{SymbolId, SymbolKind};

impl Engine<'_> {
    /// Capture slots also use Field projections. Only a declared struct
    /// field makes its stored subtree subject to definitive ownership.
    pub(super) fn containing_field(&self, target: &OwnershipPosition) -> Option<SymbolId> {
        target.path.iter().rev().find_map(|component| {
            let Component::Field(id) = *component else {
                return None;
            };
            (self.symbols.symbol(id)?.kind == SymbolKind::Field).then_some(id)
        })
    }
}

impl EvolvingScopeState {
    /// Check only overlapping guards. An acquisition *from* a field puts
    /// the debt on its new holder, never on the masked field itself.
    pub(super) fn require_owned_field(
        &mut self,
        field: SymbolId,
        values: &ConditionalFact<Option<OwnershipPosition>>,
        when: GuardId,
    ) -> Result<(), ValidationError> {
        let mut pending = Vec::new();
        for (under, value) in values
            .guarded_values(&mut self.guards, when)
            .map_err(guard_error)?
        {
            let position = value.as_ref().ok_or_else(|| {
                ValidationError::ImplementationGap("missing staged field value".into())
            })?;
            pending.push((under, position.clone()));
        }
        self.require_definitive_contents(Some(field), pending)
    }

    /// The acquired root owes restitution to the target itself. Only
    /// obligations introduced *inside* the value could escape on restore.
    pub(super) fn check_field_restitution(
        &mut self,
        field: SymbolId,
        holder: &OwnershipPosition,
        when: GuardId,
    ) -> Result<(), ValidationError> {
        let mut pending = Vec::new();
        self.enqueue_contents(holder, when, &mut pending)?;
        self.require_definitive_contents(Some(field), pending)
    }

    pub(super) fn require_definitive_contents(
        &mut self,
        field: Option<SymbolId>,
        pending: Vec<(GuardId, OwnershipPosition)>,
    ) -> Result<(), ValidationError> {
        self.check_contents(field, pending, |_, _| {})
    }

    /// Keep a stored acquisition's own constraints, even inside a definitive
    /// value. Ordinary data needs no separate holder after construction.
    pub(super) fn check_array_item(
        &mut self,
        under: GuardId,
        item: OwnershipPosition,
    ) -> Result<bool, ValidationError> {
        let mut attached = false;
        self.check_contents(None, vec![(under, item)], |state, position| {
            attached |= state
                .position(position)
                .is_some_and(|p| p.read != state.guards.falsehood())
                || state.structural_fields(position).into_iter().any(|field| {
                    matches!(
                        field,
                        StructuralField::AddressBinding
                            | StructuralField::Location
                            | StructuralField::InheritedMask(..)
                            | StructuralField::InheritedInput(_)
                            | StructuralField::AccessMask(..)
                            | StructuralField::ScopeLimit(_)
                            | StructuralField::Resource(_)
                            | StructuralField::SequenceContents
                    ) && state.structural(position, field.clone()).as_known()
                        != Some(&field.absent())
                });
        })?;
        Ok(attached)
    }

    fn check_contents(
        &mut self,
        field: Option<SymbolId>,
        mut pending: Vec<(GuardId, OwnershipPosition)>,
        mut visit: impl FnMut(&Self, &OwnershipPosition),
    ) -> Result<(), ValidationError> {
        while let Some((under, position)) = pending.pop() {
            visit(self, &position);
            let debt = self.temporary_when(&position, under)?;
            if !self.guards.is_false(debt).map_err(guard_error)? {
                return Err(match field {
                    Some(field) => ValidationError::FieldRestitution(field),
                    None => ValidationError::ExistingObligation(position),
                });
            }
            // A typed address owns its binding. Its acquired target is external
            // storage, not a stored field. The stack still settles that receipt.
            let external = self
                .structural_flag(&position, StructuralField::AddressBinding)
                .map_err(invalid)?;
            let inline = self.guards.not(external).map_err(guard_error)?;
            let inline = self.guards.and(inline, under).map_err(guard_error)?;
            if !self.guards.is_false(inline).map_err(guard_error)? {
                self.enqueue_contents(&position, inline, &mut pending)?;
            }
        }
        Ok(())
    }

    /// Call results can carry an input without naming a physical field.
    /// Include these memberships as well as the selected structural children.
    pub(super) fn enqueue_contents(
        &mut self,
        position: &OwnershipPosition,
        live: GuardId,
        children: &mut Vec<(GuardId, OwnershipPosition)>,
    ) -> Result<(), ValidationError> {
        self.enqueue_memberships(position, live, children)?;
        for component in self.child_fields(position) {
            let present = self
                .relevant_child_when(position, component)
                .map_err(invalid)?;
            let under = self.guards.and(live, present).map_err(guard_error)?;
            if !self.guards.is_false(under).map_err(guard_error)? {
                let mut child = position.clone();
                child.path.push(component);
                children.push((under, child));
            }
        }
        Ok(())
    }

    pub(super) fn enqueue_memberships(
        &mut self,
        position: &OwnershipPosition,
        live: GuardId,
        children: &mut Vec<(GuardId, OwnershipPosition)>,
    ) -> Result<(), ValidationError> {
        for membership in self.resource_memberships(position) {
            for (under, member) in membership
                .guarded_values(&mut self.guards, live)
                .map_err(guard_error)?
            {
                if let Some(member) = member {
                    children.push((under, member.clone()));
                }
            }
        }
        Ok(())
    }
}
