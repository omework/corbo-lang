//! Discharge existing operation preconditions assumed at an individual call.
//! The caller applies direct state updates; publication requires every actual
//! local return witness to satisfy the saved position requirement.
use super::*;

pub(super) fn check(
    caller: &BodyOwnership,
    callee: &BodyOwnership,
    call: &CallProofBinding,
    ids: &OwnershipIdentities,
) -> Result<(), ValidationError> {
    if !caller.proof.calls[call.invocation].result_requires_position {
        return Ok(());
    }
    let callee = &callee.proof;
    for &event in &callee.root_returns {
        let returned = &callee.events[event];
        let GuardedWitness::Return {
            when, positions, ..
        } = &returned.witness
        else {
            continue;
        };
        let mut covered = vec![];
        for (under, position) in positions {
            // A descriptor may own its inline representation while carrying
            // a real acquisition of an input interval. Independent returns
            // still fail the caller's position requirement.
            for (at, bounds) in callee
                .resources
                .bounds
                .at(&callee.resources.guards, position, returned.point, *when)
                .map_err(|error| lowering::gap(&format!("invalid result bounds: {error:?}")))?
            {
                if bounds.derived && callee.entry.input_origin(ids, bounds.storage).is_some() {
                    covered.push(vec![*under, at]);
                }
            }
            for (tail, predecessor) in callee
                .resources
                .predecessor
                .at(&callee.resources.guards, position, returned.point, *when)
                .map_err(|error| {
                    lowering::gap(&format!("invalid result position evidence: {error:?}"))
                })?
            {
                if !matches!(predecessor, SavedPredecessor::Definitive) {
                    covered.push(vec![*under, tail]);
                }
            }
        }
        if !callee
            .resources
            .guards
            .all_imply_any_terms(&[*when], &covered)
            .map_err(|error| {
                lowering::gap(&format!("invalid result position coverage: {error:?}"))
            })?
        {
            let position = call
                .results
                .iter()
                .find_map(|event| match &caller.proof.events[event.event].witness {
                    GuardedWitness::Return { positions, .. } => positions.first().map(|(_, p)| p),
                    _ => None,
                })
                .ok_or_else(|| {
                    lowering::gap("result-position requirement has no checked receiving value")
                })?;
            let label = ids.owner_label(position.owner).ok_or_else(|| {
                lowering::gap("result-position requirement has no owner identity")
            })?;
            return Err(ValidationError::NotAssignmentPlace(Region {
                label,
                path: position.path.clone(),
            }));
        }
    }
    Ok(())
}

/// Ordinary result clauses allow independent paths. Dereference promises
/// the actual bound storage, so every reachable result must prove that identity.
pub(super) fn verify_target(
    proof: &GuardedBodyProof,
    field: Component,
) -> Result<(), ValidationError> {
    let expected = InputRegion {
        parameter: 0,
        path: vec![field, Component::Target],
    };
    let guards = &proof.resources.guards;
    for &event in &proof.root_returns {
        let exit = &proof.events[event];
        let GuardedWitness::Return {
            when, positions, ..
        } = &exit.witness
        else {
            return Err(ValidationError::InvalidAddressOrigin);
        };
        let mut covered = vec![];
        for (under, position) in positions {
            for (at, address) in proof
                .resources
                .storage
                .at(guards, position, exit.point, *when)
                .map_err(|_| ValidationError::InvalidAddressOrigin)?
            {
                if proof.entry.origins.get(address) == Some(&expected) {
                    covered.push(vec![*under, at]);
                }
            }
        }
        if !guards
            .all_imply_any_terms(&[*when], &covered)
            .map_err(|_| ValidationError::InvalidAddressOrigin)?
        {
            return Err(ValidationError::InvalidAddressOrigin);
        }
    }
    Ok(())
}

/// An address in caller-created storage needs an actual surviving target.
/// Check each selected return against its guarded membership, before publishing
/// the caller's receipt. A local target cannot become a fresh independent result.
pub(super) fn verify_address_source(
    proof: &GuardedBodyProof,
    code: &CallableEffects,
    ids: &OwnershipIdentities,
    path: &[Component],
) -> Result<(), ValidationError> {
    let resources = &proof.resources;
    let guards = &resources.guards;
    let invalid = |_| ValidationError::InvalidAddressOrigin;
    for &event in &proof.root_returns {
        let exit = &proof.events[event];
        let GuardedWitness::Return {
            when, positions, ..
        } = &exit.witness
        else {
            return Err(ValidationError::InvalidAddressOrigin);
        };
        for (under, root) in positions {
            let mut binding = root.clone();
            binding.path.extend_from_slice(path);
            let mut covered = vec![];
            // An inherited binding must resolve to the declared input on
            // every exit, even when constructor and return are delegated.
            for (at, &address) in resources
                .locations
                .at(guards, &binding, exit.point, *when)
                .map_err(invalid)?
            {
                let input = proof
                    .entry
                    .origins
                    .get(&address)
                    .ok_or(ValidationError::InvalidAddressOrigin)?;
                if code.return_contract.as_ref().and_then(|c| c.inherits) != Some(input.parameter)
                    || code.parameters[input.parameter].contract.retain
                    || !input.path.contains(&Component::Target)
                {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
                covered.push(vec![at]);
            }
            for key in resources.memberships.keys().filter(|(p, _)| p == &binding) {
                for (active, member) in resources
                    .memberships
                    .at(guards, key, exit.point, *when)
                    .map_err(invalid)?
                {
                    for (at, &address) in resources
                        .storage
                        .at(guards, member, exit.point, *when)
                        .map_err(invalid)?
                    {
                        if let Some(input) = proof.entry.input_origin(ids, address)
                            && !code.parameters[input.parameter].contract.retain
                        {
                            covered.push(vec![active, at]);
                        }
                    }
                }
            }
            if !guards
                .all_imply_any_terms(&[*under, *when], &covered)
                .map_err(|_| ValidationError::InvalidAddressOrigin)?
            {
                return Err(ValidationError::InvalidAddressOrigin);
            }
        }
    }
    Ok(())
}
