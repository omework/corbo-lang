//! Preserve direct component acquisitions when the result schema determines
//! their positions. Never infer output order from a joint source contract.
use super::*;

pub(super) fn receipt(
    engine: &mut Engine<'_>, state: &mut EvolvingScopeState, source: &Place,
    ty: crate::types::TypeId, output: SlotId, origin: LabelOrigin,
) -> Result<Vec<EvolvingAction>, ValidationError> {
    let when = state.reachable();
    let values = engine.operand_evolving(state, source)?;
    let mut actions = vec![];
    for (under, value) in values.guarded_values(&mut state.guards, when).map_err(guard_error)? {
        state.set_reachable(under).map_err(state_error)?;
        let value = match value {
            Some(Operand::Constant(_)) if engine.is_scalar(ty) => ValueInit::Copy(source.clone()),
            _ if source.path.is_empty() => ValueInit::Move(source.clone()),
            _ => ValueInit::Acquire { source: source.clone(), contract: crate::types::ParameterContract { retain: false, read: false, send: false } },
        };
        actions.extend(engine.bind_value_evolving(state, output, origin, &value)?.actions);
    }
    state.set_reachable(when).map_err(state_error)?;
    Ok(actions)
}

pub(super) fn bind(
    engine: &mut Engine<'_>, state: &mut EvolvingScopeState, shape: &ValueShape,
    shapes: &ShapeTable, key: &BodyKey, constructed: bool,
    sources: &[(crate::types::TypeId, Place)], output: SlotId,
    next: &mut usize, origin: LabelOrigin,
) -> Result<Vec<EvolvingAction>, ValidationError> {
    let when = state.reachable();
    if let Some(fields) = tuple_sources(shape, shapes, engine.types, sources)? {
        // An unpack destroys the wrapper. Compose the actual receipts into
        // their typed positions so their owner stacks follow the survivors.
        let mut actions = Vec::new();
        let mut components = std::collections::BTreeMap::new();
        for (index, source) in fields.into_iter().enumerate() {
            let (ty, place) = &sources[source];
            let slot = SlotId(*next);
            *next += 1;
            actions.extend(receipt(engine, state, place, *ty, slot, origin)?);
            components.insert(Component::Index(index as u64), Place::whole(slot));
        }
        let value = ValueInit::Aggregate { ty: shape.ty, components };
        actions.extend(engine.bind_value_evolving(state, output, origin, &value)?.actions);
        return Ok(actions);
    }
    let whole = if constructed { vec![] } else {
        sources.iter().enumerate().filter(|(_, (ty, _))| *ty == shape.ty)
            .map(|(index, _)| index).collect::<Vec<_>>()
    };
    let containing = constructed || whole.is_empty() || contains_type(shape, shapes, engine.types, shape.ty)?;
    let mut remaining = when;
    let mut choices = vec![];
    for (offset, &primary) in whole.iter().enumerate() {
        let under = if !containing && offset + 1 == whole.len() { remaining } else {
            let selected = state.declared_root_predicate(key.clone(), primary);
            state.guards.and(remaining, selected).map_err(guard_error)?
        };
        let outside = state.guards.not(under).map_err(guard_error)?;
        remaining = state.guards.and(remaining, outside).map_err(guard_error)?;
        choices.push((under, Some(primary)));
    }
    if containing { choices.push((remaining, None)); }
    let mut actions = vec![];
    for (under, primary) in choices {
        if state.guards.is_false(under).map_err(guard_error)? { continue; }
        state.set_reachable(under).map_err(state_error)?;
        // A whole returned position retains its root debt. A fresh containing
        // root holds the resources as members. Both use the same guard domain;
        // this partitions one binding, never duplicates a whole scope state.
        if let Some(index) = primary {
            actions.extend(receipt(engine, state, &sources[index].1, shape.ty, output, origin)?);
        } else {
            actions.extend(engine.bind_value_evolving(state, output, origin, &ValueInit::Fresh(shape.clone()))?.actions);
        }
        for (index, (ty, source)) in sources.iter().enumerate() {
            if Some(index) == primary { continue; }
            let slot = SlotId(*next); *next += 1;
            actions.extend(receipt(engine, state, source, *ty, slot, origin)?);
            actions.extend(engine.hold_resource_evolving(state, &Place::whole(output), &Place::whole(slot))?.actions);
        }
    }
    state.set_reachable(when).map_err(state_error)?;
    Ok(actions)
}

/// A joint contract is unordered. Require a one-to-one match, with no
/// competing nested destination for any source.
fn tuple_sources(
    shape: &ValueShape,
    shapes: &ShapeTable,
    types: &crate::types::TypeTable,
    sources: &[(crate::types::TypeId, Place)],
) -> Result<Option<Vec<usize>>, ValidationError> {
    let Some(crate::types::Type::Tuple(fields)) = types.get(shape.ty) else {
        return Ok(None);
    };
    if fields.len() != sources.len() || fields.is_empty() {
        return Ok(None);
    }
    let mut result = Vec::with_capacity(fields.len());
    for ty in fields {
        let Some(index) = sources.iter().position(|(source, _)| source == ty) else {
            return Ok(None);
        };
        if result.contains(&index) {
            return Ok(None);
        }
        for field in shape.children.values() {
            if contains_type(field, shapes, types, *ty)? {
                return Ok(None);
            }
        }
        result.push(index);
    }
    Ok(Some(result))
}

/// Read the already prepared storage schema, including explicit sequence
/// storage. No source spelling, type-name exception or layout pass is used.
fn contains_type(
    shape: &ValueShape,
    shapes: &ShapeTable,
    types: &crate::types::TypeTable,
    target: crate::types::TypeId,
) -> Result<bool, ValidationError> {
    let mut pending = shape
        .children
        .values()
        .map(|child| child.ty)
        .collect::<Vec<_>>();
    if let Some(crate::types::Type::Sequence(element)) = types.get(shape.ty) {
        pending.push(*element);
    }
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if ty == target {
            return Ok(true);
        }
        if !seen.insert(ty) {
            continue;
        }
        if let Some(crate::types::Type::Sequence(element)) = types.get(ty) {
            pending.push(*element);
        }
        if let Some(child) = shapes.get(ty) {
            pending.extend(child.children.values().map(|child| child.ty));
        } else if !matches!(
            types.get(ty),
            Some(
                crate::types::Type::Builtin(_)
                    | crate::types::Type::Unit
                    | crate::types::Type::Address(_)
                    | crate::types::Type::UnsafeAddress(_)
            )
        ) {
            return Err(gap(
                "missing saved nested storage schema for a return source",
            ));
        }
    }
    Ok(false)
}
