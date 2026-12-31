//! Immediate flow instructions lower to the shared primitive dispatcher. The
//! remaining instructions require the normal call/finalization continuation.
use super::access::{guard_error, invalid};
use super::*;

impl Engine<'_> {
    pub(super) fn operand_operations_evolving(
        &mut self,
        state: &mut EvolvingScopeState,
        source: &Place,
        mut operation: impl FnMut(&mut Self, &Operand) -> Result<Operation, ValidationError>,
    ) -> Result<EvolvingTransition, ValidationError> {
        let when = state.reachable();
        let operands = self.operand_evolving(state, source)?;
        let mut result = EvolvingTransition::default();
        for (under, operand) in operands
            .guarded_values(&mut state.guards, when)
            .map_err(guard_error)?
        {
            state.set_reachable(under).map_err(invalid)?;
            let operation = operation(self, operand.as_ref().unwrap())?;
            let output = self
                .begin_operation_evolving(state, &operation)?
                .into_immediate()?;
            result.value =
                ConditionalFact::select(&state.guards, under, &output.value, &result.value)
                    .map_err(guard_error)?;
            result.actions.extend(output.actions);
        }
        state.set_reachable(when).map_err(invalid)?;
        Ok(result)
    }

    /// None identifies work for the evolving instruction continuation. The
    /// unfinished cutover must never use it to fall back to the old runner.
    pub fn immediate_instruction_evolving(
        &mut self,
        state: &mut EvolvingScopeState,
        instruction: &FlowInstruction,
    ) -> Result<Option<EvolvingTransition>, ValidationError> {
        if state
            .guards
            .is_false(state.reachable())
            .map_err(guard_error)?
        {
            return Ok(Some(EvolvingTransition::default()));
        }
        if matches!(instruction, FlowInstruction::EnterScope(_)) {
            let FlowInstruction::EnterScope(scope) = instruction else {
                unreachable!()
            };
            return Ok(Some(
                self.begin_operation_evolving(state, &Operation::EnterScope(*scope))?
                    .into_immediate()?,
            ));
        }
        self.evolving_transaction(state, |engine, state| {
            let when = state.reachable();
            let mut result = EvolvingTransition::default();
            match instruction {
                FlowInstruction::Limit(place) => {
                    let activation = state.activation();
                    engine.mark_binding(state, place, StructuralField::ScopeLimit(activation))?;
                }
                FlowInstruction::BindAddress { binding, receipt } => {
                    engine.mark_binding(state, binding, StructuralField::AddressBinding)?;
                    result = engine.hold_resource_evolving(state, binding, receipt)?;
                }
                FlowInstruction::ValueOf {
                    binding,
                    output,
                    origin,
                    shape,
                } => {
                    result = engine.resolve_target(state, binding, *output, *origin, shape)?;
                }
                FlowInstruction::Bind {
                    slot,
                    origin,
                    value,
                } => result = engine.bind_value_evolving(state, *slot, *origin, value)?,
                FlowInstruction::Reserve {
                    slot,
                    origin,
                    shape,
                } => {
                    if let Some(value) = state.slot(*slot).cloned() {
                        let empty = value
                            .predicate(&mut state.guards, |v| *v == SlotValue::Vacant)
                            .map_err(guard_error)?;
                        if !state.guards.implies(when, empty).map_err(guard_error)? {
                            return Err(ValidationError::ImplementationGap(
                                "reservation slot is already bound".into(),
                            ));
                        }
                    }
                    let destination = engine.ids.fresh_label(*origin);
                    result = engine
                        .begin_operation_evolving(
                            state,
                            &Operation::Reserve {
                                destination,
                                shape: shape.clone(),
                            },
                        )?
                        .into_immediate()?;
                    state.bind_slot(*slot, Some(destination)).map_err(invalid)?;
                }
                FlowInstruction::Access { source, write } => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::AccessOperand {
                            source: source.clone(),
                            write: *write,
                        })
                    })?;
                }
                FlowInstruction::Write { target, source } => {
                    let targets = engine.operand_evolving(state, target)?;
                    let sources = engine.operand_evolving(state, source)?;
                    fn regions(
                        state: &mut EvolvingScopeState,
                        values: &ConditionalFact<Option<Operand>>,
                        when: GuardId,
                    ) -> Result<ConditionalFact<Option<Region>>, ValidationError>
                    {
                        for (_, value) in values
                            .guarded_values(&mut state.guards, when)
                            .map_err(guard_error)?
                        {
                            owned_operand(value.as_ref().unwrap())?;
                        }
                        Ok(values.map(|value| {
                            value.as_ref().and_then(|value| match value {
                                Operand::Owned(region) => Some(region.clone()),
                                _ => None,
                            })
                        }))
                    }
                    let targets = regions(state, &targets, when)?;
                    let sources = regions(state, &sources, when)?;
                    result = engine.write_evolving_regions(state, &targets, &sources)?;
                }
                FlowInstruction::OpaqueEffect { operands } => {
                    for source in operands {
                        result.actions.extend(
                            engine
                                .operand_operations_evolving(state, source, |_, source| {
                                    Ok(Operation::AccessOperand {
                                        source: source.clone(),
                                        write: false,
                                    })
                                })?
                                .actions,
                        );
                    }
                    engine.opaque_boolean_effect_evolving(state)?;
                }
                FlowInstruction::FinishProjection(source) => {
                    // This is a compiler-owned completion boundary, not a
                    // source read. Assignment may already have consumed its
                    // receipt; only still-bound guards have a projection left.
                    let present = match state.slot(source.slot).cloned() {
                        Some(value) => value.predicate(&mut state.guards, |value| *value != SlotValue::Vacant).map_err(guard_error)?,
                        None => state.guards.falsehood(),
                    };
                    let present = state.guards.and(when, present).map_err(guard_error)?;
                    state.set_reachable(present).map_err(invalid)?;
                    let operands = engine.operand_evolving(state, source)?;
                    for (under, operand) in operands
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        let Some(Operand::Owned(region)) = operand else {
                            continue;
                        };
                        let Some(bindings) = state.binding(region.label).cloned() else {
                            continue;
                        };
                        for (under, binding) in bindings
                            .guarded_values(&mut state.guards, under)
                            .map_err(guard_error)?
                        {
                            let EncounteredBinding::Position { position, .. } = binding else {
                                continue;
                            };
                            let active = state.position_active_when(position).map_err(invalid)?;
                            let under = state.guards.and(under, active).map_err(guard_error)?;
                            if state.guards.is_false(under).map_err(guard_error)? {
                                continue;
                            }
                            state.set_reachable(under).map_err(invalid)?;
                            let mut selected = position.clone();
                            selected.path = region.path.clone();
                            engine.finish_scalar_projection_evolving(state, &selected)?;
                        }
                    }
                    state.set_reachable(when).map_err(invalid)?;
                }
                FlowInstruction::ByteRange {
                    narrow,
                    source,
                    interval,
                    output,
                    origin,
                    ty,
                    ..
                } => {
                    if let Some(value) = state.slot(*output).cloned() {
                        let empty = value
                            .predicate(&mut state.guards, |value| *value == SlotValue::Vacant)
                            .map_err(guard_error)?;
                        if !state.guards.implies(when, empty).map_err(guard_error)? {
                            return Err(ValidationError::ImplementationGap(
                                "range output is already bound".into(),
                            ));
                        }
                    }
                    let node = match origin {
                        LabelOrigin::Temporary(node) => *node,
                        LabelOrigin::Binding(symbol) => {
                            engine
                                .symbols
                                .symbol(*symbol)
                                .ok_or_else(|| {
                                    ValidationError::ImplementationGap(
                                        "unknown range binding origin".into(),
                                    )
                                })?
                                .declaration
                        }
                    };
                    let selection = engine.ids.fresh_selection(node);
                    let destination = engine.ids.fresh_label(*origin);
                    let operands = engine.operand_evolving(state, source)?;
                    for (under, operand) in operands
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        let region = owned_operand(operand.as_ref().unwrap())?;
                        state.set_reachable(under).map_err(invalid)?;
                        let selected = match interval {
                            Some(interval) => {
                                engine.interval_evolving(state, &region, *interval, selection)?
                            }
                            None => engine.dynamic_interval_evolving(state, &region, selection)?,
                        };
                        if selected.actions.iter().any(|a| a.ty != *ty) {
                            return Err(ValidationError::InvalidType(*ty));
                        }
                        // An embedded interval has no standalone descriptor
                        // allocation. Keep the selection and transfer evidence.
                        result.actions.extend(
                            selected.actions.into_iter().filter(|a| {
                                narrow.is_none() || a.kind != ActionKind::CreateInterval
                            }),
                        );
                        for (selected_when, position) in selected
                            .value
                            .guarded_values(&mut state.guards, under)
                            .map_err(guard_error)?
                        {
                            let position = position.as_ref().unwrap();
                            state.set_reachable(selected_when).map_err(invalid)?;
                            let acquired = engine.transfer_evolving(
                                state,
                                &Region {
                                    label: region.label,
                                    path: position.path.clone(),
                                },
                                destination,
                                crate::types::ParameterContract {
                                    retain: false,
                                    read: false,
                                    send: false,
                                },
                            )?;
                            result.value = ConditionalFact::select(
                                &state.guards,
                                selected_when,
                                &acquired.value,
                                &result.value,
                            )
                            .map_err(guard_error)?;
                            result.actions.extend(acquired.actions);
                            state
                                .bind_slot(
                                    narrow.as_ref().map_or(*output, |d| d.receipt),
                                    Some(destination),
                                )
                                .map_err(invalid)?;
                        }
                    }
                    state.set_reachable(when).map_err(invalid)?;
                    if let Some(descriptor) = narrow {
                        let made = engine
                            .bind_interval_descriptor(state, *output, *origin, descriptor, false)?;
                        result.value = made.value;
                        result.actions.extend(made.actions);
                    }
                }
                FlowInstruction::CheckTemporarySource(source) => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::CheckTemporarySource {
                            source: owned_operand(source)?,
                        })
                    })?;
                }
                FlowInstruction::BeginInitialization(source) => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::BeginInitialization {
                            source: owned_operand(source)?,
                        })
                    })?;
                }
                FlowInstruction::CompleteInitialization(source) => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::CompleteInitialization {
                            source: owned_operand(source)?,
                        })
                    })?;
                }
                FlowInstruction::Expand { source, shape } => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::Expand {
                            source: owned_operand(source)?,
                            shape: shape.clone(),
                        })
                    })?;
                }
                FlowInstruction::RestrictBoolean { source, value } => {
                    engine.assume_boolean_evolving(state, source, *value)?;
                }
                FlowInstruction::RestrictAlternatives { source, allowed } => {
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::RestrictAlternatives {
                            source: owned_operand(source)?,
                            allowed: allowed.clone(),
                        })
                    })?;
                }
                FlowInstruction::CaptureRegion { source, selection } => {
                    engine.capture_receiver_evolving(state, source, *selection)?;
                }
                FlowInstruction::Select {
                    source,
                    selection,
                    shape,
                } => {
                    let token = engine.ids.fresh_selection(*selection);
                    result = engine.operand_operations_evolving(state, source, |_, source| {
                        Ok(Operation::Select {
                            source: owned_operand(source)?,
                            selection: token,
                            shape: shape.clone(),
                        })
                    })?;
                    for (under, position) in result
                        .value
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        state.set_reachable(under).map_err(invalid)?;
                        state
                            .save_projection(
                                *selection,
                                position.as_ref().unwrap().path.last().copied(),
                            )
                            .map_err(invalid)?;
                    }
                    state.set_reachable(when).map_err(invalid)?;
                }
                FlowInstruction::SequenceIndex {
                    source,
                    index,
                    known_index,
                    selection,
                    shape,
                } => {
                    let receiver = engine.take_receiver_evolving(state, source, *selection)?;
                    let read = engine.operand_operations_evolving(state, index, |_, source| {
                        Ok(Operation::AccessOperand {
                            source: source.clone(),
                            write: false,
                        })
                    })?;
                    let token = engine.ids.fresh_selection(*selection);
                    if known_index.is_none() {
                        for action in &read.actions {
                            for (under, value) in action.region
                                .guarded_values(&mut state.guards, action.when)
                                .map_err(guard_error)?
                            {
                                if let Some(address) = value {
                                    state.freeze_index(*address, token, under).map_err(guard_error)?;
                                }
                            }
                        }
                    }
                    result.actions.extend(read.actions);
                    for (under, region) in receiver
                        .regions
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        state.set_reachable(under).map_err(invalid)?;
                        let selected = engine.select_element_evolving(
                            state,
                            region.as_ref().unwrap(),
                            *known_index,
                            token,
                            shape,
                        )?;
                        result.value = ConditionalFact::select(
                            &state.guards,
                            under,
                            &selected.value,
                            &result.value,
                        )
                        .map_err(guard_error)?;
                        result.actions.extend(selected.actions);
                    }
                    for (under, position) in result
                        .value
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        state.set_reachable(under).map_err(invalid)?;
                        state
                            .save_projection(
                                *selection,
                                position.as_ref().unwrap().path.last().copied(),
                            )
                            .map_err(invalid)?;
                    }
                    state.set_reachable(when).map_err(invalid)?;
                }
                FlowInstruction::RuntimeExtent(sequence) => {
                    let source = engine.owned_regions_evolving(state, sequence)?;
                    let positions = engine.resolve_evolving_regions(state, &source, false)?;
                    let when = state.reachable();
                    for (under, receiver) in positions
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        state.set_reachable(under).map_err(invalid)?;
                        engine.resize_prefix(state, receiver.as_ref().unwrap())?;
                    }
                    state.set_reachable(when).map_err(invalid)?;
                }
                FlowInstruction::TransferStaticKey { descriptor, destination } => {
                    for (place, write) in [(descriptor, false), (destination, true)] {
                        result.actions.extend(
                            engine.operand_operations_evolving(state, place, |_, source| {
                                Ok(Operation::AccessOperand { source: source.clone(), write })
                            })?.actions,
                        );
                    }
                }
                FlowInstruction::StaticDestination { scalar: None, .. } => {}
                FlowInstruction::StaticDestination {
                    scalar: Some(descriptor),
                    ..
                }
                | FlowInstruction::FreeStatic { descriptor }
                | FlowInstruction::ResolveStatic { descriptor, .. }
                | FlowInstruction::PublishStatic { descriptor, .. } => {
                    let write = matches!(
                        instruction,
                        FlowInstruction::FreeStatic { .. }
                            | FlowInstruction::PublishStatic { .. }
                            | FlowInstruction::ResolveStatic { .. }
                    );
                    result.actions.extend(
                        engine
                            .operand_operations_evolving(state, descriptor, |_, source| {
                                Ok(Operation::AccessOperand {
                                    source: source.clone(),
                                    write,
                                })
                            })?
                            .actions,
                    );
                    if let FlowInstruction::PublishStatic {
                        field,
                        item: Some(item),
                        ..
                    } = instruction
                    {
                        let regions = engine.owned_regions_evolving(state, item)?;
                        let items = engine.resolve_evolving_regions(state, &regions, false)?;
                        state.require_owned_field(*field, &items, when)?;
                        for (under, item) in items
                            .guarded_values(&mut state.guards, when)
                            .map_err(guard_error)?
                        {
                            state.set_reachable(under).map_err(invalid)?;
                            engine.publish_contents(state, item.as_ref().unwrap())?;
                        }
                        state.set_reachable(when).map_err(invalid)?;
                    }
                    if let FlowInstruction::ResolveStatic {
                        output,
                        shape,
                        origin,
                        ..
                    } = instruction
                    {
                        let made = engine.bind_value_evolving(
                            state,
                            *output,
                            *origin,
                            &ValueInit::Fresh(shape.clone()),
                        )?;
                        result.value = made.value;
                        result.actions.extend(made.actions);
                    }
                }
                FlowInstruction::PublishStorage { sequence, item } => {
                    let source = engine.owned_regions_evolving(state, sequence)?;
                    let positions = engine.resolve_evolving_regions(state, &source, true)?;
                    let item = engine.owned_regions_evolving(state, item)?;
                    let items = engine.resolve_evolving_regions(state, &item, false)?;
                    let when = state.reachable();
                    for (under, receiver) in positions
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        let receiver = receiver.as_ref().unwrap();
                        let field = engine.containing_field(receiver).ok_or_else(|| {
                            ValidationError::ImplementationGap("missing storage field".into())
                        })?;
                        state.require_owned_field(field, &items, under)?;
                        state.set_reachable(under).map_err(invalid)?;
                        engine.resize_prefix(state, receiver)?;
                    }
                    state.set_reachable(when).map_err(invalid)?;
                    let mut moved =
                        engine.evolving_action(state, ActionKind::Move, positions.clone())?;
                    moved.related = items.clone();
                    result.actions.push(moved);
                    for (under, item) in items
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        state.set_reachable(under).map_err(invalid)?;
                        engine.publish_contents(state, item.as_ref().unwrap())?;
                    }
                    state.set_reachable(when).map_err(invalid)?;
                    result.actions.push(engine.evolving_action(
                        state,
                        ActionKind::Mutate,
                        positions,
                    )?);
                }
                FlowInstruction::StorageDestination {
                    sequence,
                    offset,
                    scalar,
                } => {
                    for operand in std::iter::once(offset).chain(scalar.iter()) {
                        result.actions.extend(
                            engine
                                .operand_operations_evolving(state, operand, |_, source| {
                                    Ok(Operation::AccessOperand {
                                        source: source.clone(),
                                        write: false,
                                    })
                                })?
                                .actions,
                        );
                    }
                    let source = engine.owned_regions_evolving(state, sequence)?;
                    let positions = engine.resolve_evolving_regions(state, &source, true)?;
                    let when = state.reachable();
                    for (under, receiver) in positions
                        .guarded_values(&mut state.guards, when)
                        .map_err(guard_error)?
                    {
                        let receiver = receiver.as_ref().unwrap();
                        state.set_reachable(under).map_err(invalid)?;
                        engine.require_original_prefix(state, receiver)?;
                        if scalar.is_some() {
                            engine.resize_prefix(state, receiver)?;
                        }
                    }
                    state.set_reachable(when).map_err(invalid)?;
                    if scalar.is_some() {
                        result.actions.push(engine.evolving_action(
                            state,
                            ActionKind::Mutate,
                            positions,
                        )?);
                    }
                }
                FlowInstruction::SequenceQuery {
                    source,
                    output,
                    origin,
                    shape,
                    kind,
                } => {
                    let drop_last = matches!(kind, crate::types::SequenceQueryKind::DropLast(_));
                    result.actions.extend(
                        engine
                            .operand_operations_evolving(state, source, |_, source| {
                                Ok(Operation::AccessOperand {
                                    source: source.clone(),
                                    write: drop_last,
                                })
                            })?
                            .actions,
                    );
                    if drop_last {
                        let regions = engine.owned_regions_evolving(state, source)?;
                        let positions = engine.resolve_evolving_regions(state, &regions, true)?;
                        let when = state.reachable();
                        for (under, receiver) in positions
                            .guarded_values(&mut state.guards, when)
                            .map_err(guard_error)?
                        {
                            state.set_reachable(under).map_err(invalid)?;
                            let receiver = receiver.as_ref().unwrap();
                            engine.require_original_prefix(state, receiver)?;
                            engine.resize_prefix(state, receiver)?;
                        }
                        state.set_reachable(when).map_err(invalid)?;
                    }
                    let made = engine.bind_value_evolving(
                        state,
                        *output,
                        *origin,
                        &ValueInit::Fresh(shape.clone()),
                    )?;
                    result.value = made.value;
                    result.actions.extend(made.actions);
                }
                FlowInstruction::AddressOf {
                    source,
                    output,
                    origin,
                    shape,
                } => {
                    if !matches!(
                        engine.types.get(shape.ty),
                        Some(crate::types::Type::Address(_) | crate::types::Type::UnsafeAddress(_))
                    ) {
                        return Err(ValidationError::ImplementationGap(
                            "address output needs native address type".into(),
                        ));
                    }
                    result.actions.extend(
                        engine
                            .operand_operations_evolving(state, source, |_, source| {
                                Ok(Operation::AccessOperand {
                                    source: source.clone(),
                                    write: false,
                                })
                            })?
                            .actions,
                    );
                    let made = engine.bind_value_evolving(
                        state,
                        *output,
                        *origin,
                        &ValueInit::Fresh(shape.clone()),
                    )?;
                    if matches!(
                        engine.types.get(shape.ty),
                        Some(crate::types::Type::UnsafeAddress(_))
                    ) {
                        engine.duplicate_location(state, source, *output, shape.ty)?;
                    } else if matches!(
                        source.path.last(),
                        Some(crate::ownership::flow::Projection::Static(
                            Component::Target
                        ))
                    ) {
                        // Only the successful resolution edge forms this location.
                        // valueof acquires the target, never the transient address.
                        for (under, p) in engine.binding_positions(state, source)? {
                            state.set_reachable(under).map_err(invalid)?;
                            let storage = state.structural(&p, StructuralField::Storage).clone();
                            for (live, q) in engine.binding_positions(state, &Place::whole(*output))? {
                                state.set_reachable(live).map_err(invalid)?;
                                state
                                    .update_structural(q, StructuralField::Location, storage.clone())
                                    .map_err(invalid)?;
                            }
                        }
                        state.set_reachable(when).map_err(invalid)?;
                    }
                    result.value = made.value;
                    result.actions.extend(made.actions);
                }
                FlowInstruction::Compute {
                    output,
                    origin,
                    computation,
                } => {
                    if !engine.is_scalar(computation.shape.ty) {
                        return Err(ValidationError::NotScalar(computation.shape.ty));
                    }
                    let mut right_start = 0;
                    for (operand, &expected) in
                        computation.operands.iter().zip(&computation.operand_types)
                    {
                        if !engine.is_scalar(expected) {
                            return Err(ValidationError::NotScalar(expected));
                        }
                        if let ScalarOperand::Place(source) = operand {
                            let read = engine.operand_operations_evolving(
                                state,
                                source,
                                |engine, source| {
                                    if let Operand::Constant(value) = source {
                                        if value.ty != expected {
                                            return Err(ValidationError::TypeMismatch {
                                                expected,
                                                actual: value.ty,
                                            });
                                        }
                                        engine.check_constant(*value)?;
                                    }
                                    Ok(Operation::AccessOperand {
                                        source: source.clone(),
                                        write: false,
                                    })
                                },
                            )?;
                            for action in &read.actions {
                                if action.ty != expected {
                                    return Err(ValidationError::TypeMismatch {
                                        expected,
                                        actual: action.ty,
                                    });
                                }
                            }
                            right_start = result.actions.len();
                            result.actions.extend(read.actions);
                        }
                    }
                    let made = engine.bind_value_evolving(
                        state,
                        *output,
                        *origin,
                        &ValueInit::Fresh(computation.shape.clone()),
                    )?;
                    if right_start != 0
                        && let Some(comparison) = ScalarComputation::integer_comparison(computation.operator)
                        && matches!(engine.types.get(computation.operand_types[0]),
                            Some(crate::types::Type::Builtin(k)) if crate::types::operations::integer(*k))
                    {
                        let storage = engine.evolving_storage(state, &made.value, when)?;
                        let mut predicate = engine.evolving_boolean_contents(state, &storage)?;
                        let (left, right) = result.actions.split_at(right_start);
                        for a in left {
                            for b in right {
                                state.comparison_facts(a, b, &mut predicate, comparison)?;
                            }
                        }
                        engine.install_evolving_boolean_contents(state, &storage, &predicate)?;
                    }
                    result.value = made.value;
                    result.actions.extend(made.actions);
                }
                FlowInstruction::Rebind { .. }
                | FlowInstruction::Capture { .. }
                | FlowInstruction::OpenCapture { .. }
                | FlowInstruction::Suspend
                | FlowInstruction::Assign { .. }
                | FlowInstruction::Replace { .. }
                | FlowInstruction::Unpack { .. }
                | FlowInstruction::Finish { .. }
                | FlowInstruction::Invoke { .. }
                | FlowInstruction::Finalize(_)
                | FlowInstruction::AppendSequence { .. }
                | FlowInstruction::LeaveScope { .. } => return Ok(None),
                FlowInstruction::EnterScope(_) => {
                    unreachable!("scope entry is outside primitive rollback")
                }
            }
            Ok(Some(result))
        })
    }
}
fn owned_operand(operand: &Operand) -> Result<Region, ValidationError> {
    match operand {
        Operand::Owned(region) => Ok(region.clone()),
        Operand::Constant(value) => Err(ValidationError::ConstantAssignment(*value)),
    }
}
