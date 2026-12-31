//! Discharge existing operation preconditions assumed at an individual call.
//! The caller applies direct state updates; publication requires every actual
//! local return witness to satisfy the saved position requirement.
use super::*;

pub(super) fn check(
    caller: &BodyOwnership,
    bodies: &HashMap<BodyKey, BodyOwnership>,
    call: &CallProofBinding,
    ids: &OwnershipIdentities,
    projection: Option<Component>,
) -> Result<(), ValidationError> {
    if projection.is_none() && !caller.proof.calls[call.invocation].result_requires_position {
        return Ok(());
    }
    let mut pending = vec![&call.callee];
    let mut visited = HashSet::new();
    while let Some(key) = pending.pop() {
        if !visited.insert(key) {
            continue;
        }
        let callee = &bodies[key].proof;
        for &event in &callee.root_returns {
            let returned = &callee.events[event];
            let GuardedWitness::Return {
                when, positions, ..
            } = &returned.witness
            else {
                return Err(lowering::gap("missing result witness"));
            };
            let guards = &callee.resources.guards;
            let roots = positions
                .iter()
                .map(|(guard, _)| *guard)
                .collect::<Vec<_>>();
            if !guards
                .all_imply_any(&[*when], &roots)
                .map_err(|_| lowering::gap("invalid return guard"))?
            {
                return missing_origin(caller, call, ids, projection);
            }
            for (under, root) in positions {
                let mut covered = vec![];
                position_evidence(callee, ids, root, returned.point, *when, &mut covered)?;
                let mut required = vec![];
                if let Some(field) = projection {
                    let Component::Alternative(tag, _) = field else {
                        return Err(lowering::gap("invalid result component"));
                    };
                    // A different tag cannot execute this assignment. Every
                    // successful exit needs evidence, even when a result clause
                    // permits independent returns.
                    for (active, _) in callee
                        .resources
                        .alternatives
                        .at(guards, &(root.clone(), tag), returned.point, *when)
                        .map_err(|e| lowering::gap(&format!("invalid result variant: {e:?}")))?
                    {
                        required.push(vec![*when, *under, active]);
                    }
                    if required.is_empty() {
                        continue;
                    }
                    let mut child = root.clone();
                    child.path.push(field);
                    position_evidence(callee, ids, &child, returned.point, *when, &mut covered)?;
                    // A signature-created child can represent an unchanged
                    // inner result. Follow only the same component of that call.
                    for (active, address) in callee
                        .resources
                        .storage
                        .at(guards, &child, returned.point, *when)
                        .map_err(|_| lowering::gap("invalid selected storage"))?
                    {
                        if let Some((source, path)) = callee.resources.birth_coordinate(*address)
                            && path == [field]
                            && let Some(index) = callee.result_invocation(source)
                        {
                            let nested = &callee.calls[index];
                            if forwards_inputs(callee, index, &bodies[&nested.key].effects, ids)? {
                                pending.push(&nested.key);
                                covered.push(vec![active]);
                            }
                        }
                    }
                } else {
                    required.push(vec![*when, *under]);
                }
                for terms in required {
                    if !guards
                        .all_imply_any_terms(&terms, &covered)
                        .map_err(|error| {
                            lowering::gap(&format!("invalid result position coverage: {error:?}"))
                        })?
                    {
                        return missing_origin(caller, call, ids, projection);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Both whole results and selected payloads must lead to an existing
/// position or to a derived interval of actual input storage.
fn position_evidence(
    proof: &GuardedBodyProof,
    ids: &OwnershipIdentities,
    position: &OwnershipPosition,
    point: StoragePointId,
    when: GuardId,
    covered: &mut Vec<Vec<GuardId>>,
) -> Result<(), ValidationError> {
    let resources = &proof.resources;
    for (at, bounds) in resources
        .bounds
        .at(&resources.guards, position, point, when)
        .map_err(|error| lowering::gap(&format!("invalid result bounds: {error:?}")))?
    {
        if bounds.derived && proof.entry.input_origin(ids, bounds.storage).is_some() {
            covered.push(vec![at]);
        }
    }
    for (tail, predecessor) in resources
        .predecessor
        .at(&resources.guards, position, point, when)
        .map_err(|error| lowering::gap(&format!("invalid result predecessor: {error:?}")))?
    {
        if !matches!(predecessor, SavedPredecessor::Definitive) {
            covered.push(vec![tail]);
        }
    }
    Ok(())
}

/// A fresh argument of an inner call cannot supply a restitution destination
/// to the outer caller. Require the exact saved entry storage on every guard.
fn forwards_inputs(
    parent: &GuardedBodyProof,
    index: usize,
    callee: &CallableEffects,
    ids: &OwnershipIdentities,
) -> Result<bool, ValidationError> {
    let Some(contract) = &callee.return_contract else {
        return Ok(false);
    };
    let entry = &parent.events[parent.calls[index].entry];
    let GuardedWitness::CallEnter { inputs, .. } = &entry.witness else {
        return Err(lowering::gap("missing forwarded call inputs"));
    };
    let guards = &parent.resources.guards;
    let mut found = false;
    for source in contract.alternatives.iter().flatten() {
        let parameter = source.parameter;
        if callee.parameters[parameter].contract.retain || inputs[parameter].is_empty() {
            return Ok(false);
        }
        for (under, input) in &inputs[parameter] {
            let mut covered = vec![];
            for (at, address) in parent
                .resources
                .storage
                .at(guards, input, entry.point, *under)
                .map_err(|_| lowering::gap("invalid forwarded argument"))?
            {
                if parent.entry.input_origin(ids, *address).is_some() {
                    covered.push(at);
                }
            }
            if !guards
                .all_imply_any(&[*under], &covered)
                .map_err(|_| lowering::gap("invalid forwarded input guard"))?
            {
                return Ok(false);
            }
            found = true;
        }
    }
    Ok(found)
}

fn missing_origin(
    caller: &BodyOwnership,
    call: &CallProofBinding,
    ids: &OwnershipIdentities,
    projection: Option<Component>,
) -> Result<(), ValidationError> {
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
    let label = ids
        .owner_label(position.owner)
        .ok_or_else(|| lowering::gap("result-position requirement has no owner identity"))?;
    let mut region = Region {
        label,
        path: position.path.clone(),
    };
    Err(if let Some(field) = projection {
        region.path.push(field);
        ValidationError::NoRestitutionOrigin(region)
    } else {
        ValidationError::NotAssignmentPlace(region)
    })
}

/// Ordinary result clauses allow independent paths. Dereference promises
/// the actual bound storage, so every reachable result must prove that identity.
pub(super) fn verify_target(
    proof: &GuardedBodyProof,
    field: Component,
    payload: Option<crate::symbol::SymbolId>,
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
        let mut required = vec![];
        if payload.is_none() {
            required.push(vec![*when]);
        }
        for (under, root) in positions {
            let mut position = root.clone();
            if let Some(tag) = payload {
                for (active, _) in proof
                    .resources
                    .alternatives
                    .at(guards, &(root.clone(), tag), exit.point, *when)
                    .map_err(|_| ValidationError::InvalidAddressOrigin)?
                {
                    required.push(vec![*under, active]);
                }
                position.path.push(Component::Alternative(tag, 0));
            }
            for (at, address) in proof
                .resources
                .storage
                .at(guards, &position, exit.point, *when)
                .map_err(|_| ValidationError::InvalidAddressOrigin)?
            {
                if proof.entry.origins.get(address) == Some(&expected) {
                    covered.push(vec![*under, at]);
                }
            }
        }
        for terms in required {
            if !guards
                .all_imply_any_terms(&terms, &covered)
                .map_err(|_| ValidationError::InvalidAddressOrigin)?
            {
                return Err(ValidationError::InvalidAddressOrigin);
            }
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
    sibling: Option<&[Component]>,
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
                        if let Some(path) = sibling {
                            // The descriptor must carry this very result's
                            // sibling on every exit. Matching types is insufficient.
                            let mut origin = root.clone();
                            origin.path.extend_from_slice(path);
                            for (live, &storage) in resources
                                .storage
                                .at(guards, &origin, exit.point, *when)
                                .map_err(invalid)?
                            {
                                if storage == address {
                                    covered.push(vec![active, at, live]);
                                }
                            }
                        } else if let Some(input) = proof.entry.input_origin(ids, address)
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
