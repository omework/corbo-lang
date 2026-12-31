//! Prepare operation requirements and internal result candidates once from
//! the lowered slots. Invocation itself only applies the saved interface.
use super::*;

/// Check each installation against the constructor's declared source.
/// Bindings record the physical field separately from the input contract.
pub(super) fn address_bindings(
    code: &CallableEffects,
) -> Result<Vec<(Component, usize)>, (NodeId, ValidationError)> {
    let mut bindings = vec![];
    for step in code.graph.blocks.iter().flat_map(|b| &b.instructions) {
        let FlowInstruction::BindAddress { binding, receipt } = &step.instruction else {
            continue;
        };
        if binding.path.is_empty() {
            continue;
        } // A local address owns its own receipt.
        let invalid = || (step.node, ValidationError::InvalidAddressOrigin);
        let [Projection::Static(field)] = binding.path.as_slice() else {
            return Err(invalid());
        };
        let input = code
            .parameters
            .iter()
            .position(|p| p.slot == receipt.slot && !p.contract.retain && receipt.path.is_empty())
            .ok_or_else(invalid)?;
        if !declares_input(code, input) {
            return Err(invalid());
        }
        if bindings.iter().any(|&(f, i)| f == *field && i != input) {
            return Err(invalid());
        }
        if !bindings.contains(&(*field, input)) {
            bindings.push((*field, input));
        }
    }
    Ok(bindings)
}

pub(super) fn declares_input(code: &CallableEffects, input: usize) -> bool {
    code.return_contract.as_ref().is_some_and(|c| {
        !c.alternatives.is_empty()
            && c.alternatives
                .iter()
                .all(|g| g.contains(&crate::types::ReturnSource::input(input)))
    })
}

/// Only inline struct fields have unconditional paths. Variant payloads
/// and sequence elements have separate presence guards.
pub(super) fn inline_fields(
    shape: &ValueShape,
    types: &TypeTable,
    mut visit: impl FnMut(&[Component], TypeId),
) {
    let mut pending = vec![(shape, Vec::new())];
    while let Some((parent, path)) = pending.pop() {
        for (&field, child) in &parent.children {
            let Component::Field(_) = field else { continue };
            let mut selected = path.clone();
            selected.push(field);
            visit(&selected, child.ty);
            if matches!(types.get(child.ty), Some(Type::Struct { .. })) {
                pending.push((child, selected));
            }
        }
    }
}

pub(super) fn address_paths(
    shape: &ValueShape,
    types: &TypeTable,
) -> Vec<(Vec<Component>, TypeId)> {
    // A standalone Address has the same source obligation as a stored
    // address, with the empty path identifying the descriptor itself.
    if let Some(Type::Address(target)) = types.get(shape.ty) {
        return vec![(Vec::new(), *target)];
    }
    let mut addresses = vec![];
    inline_fields(shape, types, |path, ty| {
        if let Some(Type::Address(target) | Type::UnsafeAddress(target)) = types.get(ty) {
            addresses.push((path.to_vec(), *target));
        }
    });
    addresses
}

/// A single address field can carry a single declared acquisition. Resolve
/// the formal field path before comparing types. Selecting an existing holder
/// (for example an item of [Handle<T>]) must keep the holder itself.
pub(super) fn carried_address(
    code: &CallableEffects,
    types: &TypeTable,
    shapes: &ShapeTable,
) -> Option<(Vec<Component>, usize, crate::types::TypeId)> {
    let contract = code.return_contract.as_ref()?;
    let [group] = contract.alternatives.as_slice() else {
        return None;
    };
    let [source] = group.as_slice() else {
        return None;
    };
    if !contract.caller_scoped && !source.partial {
        return None;
    }
    let parameter = &code.parameters[source.parameter];
    if parameter.contract.retain {
        return None;
    }
    let output = shapes.get(code.return_type)?;
    let mut fields = address_paths(output, types).into_iter();
    let (field, target) = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let mut root = shapes.get(parameter.ty)?;
    for &id in &source.fields {
        root = root.children.get(&Component::Field(id))?;
    }
    if source.partial {
        let mut pending = vec![root];
        let mut found = false;
        while let Some(parent) = pending.pop() {
            for ty in shapes
                .element(parent.ty)
                .into_iter()
                .chain(parent.children.values().map(|child| child.ty))
            {
                if ty == code.return_type {
                    return None;
                }
                found |= ty == target;
            }
            pending.extend(parent.children.values());
        }
        if !found {
            return None;
        }
    } else if root.ty != target {
        return None;
    }
    Some((field, source.parameter, target))
}

/// Only locally produced scalar slots qualify. A descriptor, argument,
/// captured field or opaque call output cannot establish independence.
/// This selects a candidate before scheduling. The ordinary live-return
/// and certificate checks must still verify every exit of the closure.
pub(super) fn independent_scalar_closure(code: &CallableEffects, types: &TypeTable) -> bool {
    if !code.parameters.iter().any(|p| p.descriptor)
        || !matches!(types.get(code.return_type), Some(Type::Builtin(k)) if *k != crate::ast::BuiltinTypeKind::Str)
    {
        return false;
    }
    let mut local = HashSet::new();
    for op in code.graph.blocks.iter().flat_map(|b| &b.instructions) {
        match &op.instruction {
            FlowInstruction::Bind {
                slot,
                value:
                    ValueInit::Fresh(_)
                    | ValueInit::Copy(_)
                    | ValueInit::Boolean(..)
                    | ValueInit::Materialize { .. },
                ..
            }
            | FlowInstruction::Compute { output: slot, .. } => {
                local.insert(*slot);
            }
            FlowInstruction::Reserve { slot, shape, .. } if shape.ty == code.return_type => {
                local.insert(*slot);
            }
            FlowInstruction::Bind {
                slot,
                value: ValueInit::Acquire { source, .. },
                ..
            } if source.path.is_empty() && local.contains(&source.slot) => {
                local.insert(*slot);
            }
            _ => {}
        }
    }
    code.graph
        .blocks
        .iter()
        .all(|block| match block.terminator {
            Terminator::Exit {
                value: Some(slot), ..
            } => local.contains(&slot),
            Terminator::Exit { value: None, .. } => false,
            _ => true,
        })
}

pub(super) fn propagate_positions(
    code: &CallableEffects,
    effects: &EffectTable,
    positions: &mut HashSet<SlotId>,
) {
    if positions.is_empty() {
        return;
    }
    // An acquired result can flow through several temporary argument
    // slots. Follow only the declared whole-source relationship. Every
    // producer reached this way must discharge the very same position
    // precondition against its own local exits before publication.
    let mut predecessors = HashMap::new();
    for located in code.graph.blocks.iter().flat_map(|b| &b.instructions) {
        match &located.instruction {
            FlowInstruction::Bind {
                slot,
                value: ValueInit::Acquire { source, contract },
                ..
            } if source.path.is_empty() && !contract.retain => {
                predecessors.insert(*slot, source.slot);
            }
            FlowInstruction::Invoke {
                callee,
                arguments,
                output,
                ..
            } => {
                let Some(signature) = effects.entries.get(callee) else {
                    continue;
                };
                let Some(contract) = &signature.return_contract else {
                    continue;
                };
                let [group] = contract.alternatives.as_slice() else {
                    continue;
                };
                let [source] = group.as_slice() else { continue };
                let Some(place) = arguments.get(source.parameter) else {
                    continue;
                };
                let parameter = &signature.parameters[source.parameter];
                if source.fields.is_empty()
                    && place.path.is_empty()
                    && parameter.ty == signature.return_type
                    && !parameter.contract.retain
                {
                    predecessors.insert(*output, place.slot);
                }
            }
            _ => {}
        }
    }
    let mut pending = positions.iter().copied().collect::<Vec<_>>();
    while let Some(slot) = pending.pop() {
        if let Some(&source) = predecessors.get(&slot)
            && positions.insert(source)
        {
            pending.push(source);
        }
    }
}

/// A consumed Future supplies the contract of the operation that produced
/// it. Follow the actual wait result through whole-value bindings only.
/// In particular, neither calling an ordinary method named join nor returning
/// another value of the same type makes the result a forwarded wait.
fn forwarded_wait(code: &CallableEffects, types: &TypeTable) -> Option<(usize, BodyKey)> {
    let mut inputs = HashMap::new();
    for (i, p) in code.parameters.iter().enumerate() {
        if p.contract.retain && matches!(types.get(p.ty), Some(Type::Future(_))) {
            inputs.insert(p.slot, i);
        }
    }
    if inputs.is_empty() {
        return None;
    }
    // Follow single-definition, whole-value edges backwards. A block's
    // position in the graph is not a guarantee of its execution order.
    let mut aliases = HashMap::<SlotId, Option<SlotId>>::new();
    let mut waits = HashMap::new();
    for block in &code.graph.blocks {
        for step in &block.instructions {
            let (slot, source) = match &step.instruction {
                FlowInstruction::Bind {
                    slot,
                    value: ValueInit::Acquire { source, .. } | ValueInit::Move(source),
                    ..
                } => (*slot, Some(source)),
                FlowInstruction::Assign {
                    target,
                    source,
                    effect,
                    ..
                } if target.path.is_empty() => (
                    target.slot,
                    (*effect == AssignmentEffect::Produced).then_some(source),
                ),
                FlowInstruction::Bind { slot, .. } | FlowInstruction::Rebind { slot, .. } => {
                    (*slot, None)
                }
                FlowInstruction::Replace { target, .. } | FlowInstruction::Write { target, .. }
                    if target.path.is_empty() =>
                {
                    (target.slot, None)
                }
                _ => continue,
            };
            let origin = source.filter(|p| p.path.is_empty()).map(|p| p.slot);
            aliases
                .entry(slot)
                .and_modify(|previous| *previous = None)
                .or_insert(origin);
        }
        // Lowering emits this pair for both await and consuming join.
        for pair in block.instructions.windows(2) {
            if let FlowInstruction::OpenCapture {
                source, outputs, ..
            } = &pair[0].instruction
                && source.path.is_empty()
                && let FlowInstruction::Invoke {
                    arguments,
                    callee,
                    output,
                    descriptor: None,
                    ..
                } = &pair[1].instruction
                && arguments
                    .iter()
                    .cloned()
                    .eq(outputs.iter().copied().map(Place::whole))
            {
                waits.insert(*output, (source.slot, callee));
            }
        }
    }
    let origin = |mut slot| {
        for _ in 0..=aliases.len() {
            match aliases.get(&slot) {
                None => return Some(slot),
                Some(Some(previous)) => slot = *previous,
                Some(None) => return None,
            }
        }
        None
    };
    let mut result = None;
    for block in &code.graph.blocks {
        if let Terminator::Exit {
            value: Some(slot), ..
        } = block.terminator
        {
            let &(future, callee) = waits.get(&origin(slot)?)?;
            let wait = (*inputs.get(&origin(future)?)?, callee.clone());
            if result.as_ref().is_some_and(|earlier| earlier != &wait) {
                return None;
            }
            result = Some(wait);
        }
    }
    result
}

/// Preserve capture indices for local conformance. Caller application opens
/// the consumed frames and applies the same saved contract to the real inputs.
pub(super) fn completion_contracts(
    program: &Program,
    types: &TypeTable,
    effects: &mut EffectTable,
) {
    let mut pending = HashMap::new();
    for (key, code) in &effects.entries {
        if program
            .signature_of(key.declaration)
            .is_some_and(|sig| sig.return_clauses.is_none())
            && let Some(wait) = forwarded_wait(code, types)
        {
            pending.insert(key.clone(), wait);
        }
    }
    while !pending.is_empty() {
        let ready: Vec<_> = pending
            .iter()
            .filter(|(_, (_, child))| !pending.contains_key(child))
            .map(|(key, _)| key.clone())
            .collect();
        if ready.is_empty() {
            break;
        }
        for key in ready {
            let (input, child) = pending.remove(&key).unwrap();
            let Some(original) = effects
                .entries
                .get(&child)
                .and_then(|c| c.return_contract.as_ref())
            else {
                continue;
            };
            let mut alternatives = original.alternatives.clone();
            for source in alternatives.iter_mut().flatten() {
                source.captures.insert(0, source.parameter);
                source.parameter = input;
            }
            let code = Arc::make_mut(effects.entries.get_mut(&key).unwrap());
            if let Some(contract) = code.return_contract.as_mut() {
                contract.alternatives = alternatives;
                effects.completions.insert(key, (input, child));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ownership::integration_tests::typed;

    fn resolved(source: &str) -> Program {
        let mut program = typed(source);
        OwnershipAnalyzer::new().resolve(&mut program).unwrap();
        assert!(program.ownership().unwrap().is_complete());
        program
    }

    #[test]
    fn only_a_proved_local_scalar_can_supply_the_internal_closure_result() {
        let program =
            resolved("fn main()i64{let n=7;let f=|x:i64|{n+=x;let r=n;return r;};return f(3);}");
        let info = program.ownership().unwrap();
        let closure = info
            .bodies()
            .find(|b| b.effects.parameters.iter().any(|p| p.descriptor))
            .unwrap();
        let proof = info
            .effects()
            .contract(&closure.effects.key)
            .unwrap()
            .return_proof
            .as_ref()
            .unwrap();
        assert!(proof.origins.is_empty());
        assert!(Arc::ptr_eq(proof.proof(), &closure.proof));

        let mut direct = typed("fn main()i64{let f=|x:i64|{return x;};return f(3);}");
        assert!(OwnershipAnalyzer::new().resolve(&mut direct).is_err());
        assert!(direct.ownership().is_none());
    }

    #[test]
    fn a_chain_requires_every_forwarding_call_to_supply_a_position() {
        let code = concat!(
            "struct Item{new(){}}",
            "fn first(x:Item)Item from x{return x;}",
            "fn pass(x:Item)Item from x{return x;}",
            "fn main(){let item=Item::new();{let part:=pass(pass(first(item)));}let restored:=item;}"
        );
        let program = resolved(code);
        let count = program
            .ownership()
            .unwrap()
            .bodies()
            .flat_map(|b| &b.proof.calls)
            .filter(|c| c.result_requires_position)
            .count();
        assert_eq!(count, 3);

        let mut fresh = typed(&code.replacen("return x;", "return Item::new();", 1));
        let errors = OwnershipAnalyzer::new().resolve(&mut fresh).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.error, ValidationError::NotAssignmentPlace(_))),
            "{errors:?}"
        );
        assert!(fresh.ownership().is_none());
    }

    #[test]
    fn conditional_acquisition_requires_only_the_success_position_before_publication() {
        let source = concat!(
            "struct Item{new(){}}enum Maybe{Some(Item),#(?)None}",
            "fn get(x:Item,ok:bool)Maybe from x{if ok{return Maybe::Some(x);}return Maybe::None;}",
            "fn main(){let i=Item::new();if let part:=get(i,true){}let restored:=i;}"
        );
        let program = resolved(source);
        let info = program.ownership().unwrap();
        let effects = info.effects();
        let mut projections = effects.projected_results.values();
        let field = *projections.next().unwrap();
        assert!(matches!(field, Component::Alternative(_, 0)));
        assert!(projections.next().is_none());
        assert!(
            effects
                .rhs_mutations
                .values()
                .flat_map(|table| table.values())
                .any(|rhs| rhs.projected_result == Some(field))
        );
        let mut mixed = typed(&source.replace("Maybe::None;", "Maybe::Some(Item::new());"));
        let errors = OwnershipAnalyzer::new().resolve(&mut mixed).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.error, ValidationError::NoRestitutionOrigin(_)))
        );
        assert!(mixed.ownership().is_none());
    }

    #[test]
    fn byte_selection_keeps_the_exact_projection_and_originating_field() {
        let p = resolved(concat!(
            "struct Bytes{first:[u8];second:[u8];new(){}",
            "fn part(self)[u8] from self.second{return self.second[0..0];}}",
            "fn main(){let bytes=Bytes::new();let part:=bytes.part();}"
        ));
        let info = p.ownership().unwrap();
        let (link, row) = info
            .call_bindings()
            .flat_map(|l| l.output_regions.iter().map(move |r| (l, r)))
            .find(|(_, r)| {
                matches!(&r.origin, OutputOrigin::Input(input)
                if matches!(input.path.as_slice(), [Component::Field(_),Component::Interval(..)]))
            })
            .unwrap();
        let OutputOrigin::Input(input) = &row.origin else {
            unreachable!()
        };
        let field = link
            .input_regions
            .iter()
            .find(|r| r.input.path == input.path[..1])
            .unwrap();
        assert!(!row.actuals.is_empty());
        for (_, value) in &row.actuals {
            let BoundValue::Owned { storage, .. } = value.value else {
                panic!("missing byte storage")
            };
            assert!(field.actuals.iter().any(
                |a| matches!(a.value, BoundValue::Owned { storage: id, .. } if id == storage)
            ));
        }
    }

    #[test]
    fn forwarded_member_keeps_its_guarded_holder_and_own_construction() {
        let p = resolved(concat!(
            "struct Leaf{new(){}}struct Box{leaf:Leaf;",
            "new(x:retain Leaf) from x{self.leaf=x;}}",
            "fn wrap(x:retain Leaf)Box from x{return Box::new(x);}",
            "fn make()Box{return wrap(Leaf::new());}fn main(){let b=make();}"
        ));
        let info = p.ownership().unwrap();
        let row = info
            .call_bindings()
            .flat_map(|l| &l.output_regions)
            .find(|r| r.resource_membership && matches!(r.origin, OutputOrigin::CallResult { .. }))
            .unwrap();
        let BoundValue::Owned { storage, .. } = row.formal.value else {
            unreachable!()
        };
        assert!(row.actuals.is_empty());
        assert!(!row.projections.is_empty());
        for projection in &row.projections {
            assert_ne!(projection.formal_parent, storage);
            assert!(projection.path.is_empty());
        }
    }

    #[test]
    fn scalar_copy_preserves_the_read_result_boundary() {
        let source = concat!(
            "fn identity(x:read usize)usize from x{return x;}",
            "fn main()usize{return identity(identity(u64::SIZE));}"
        );
        let mut p = typed(source);
        let errors = OwnershipAnalyzer::new().resolve(&mut p).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.error, ValidationError::ReadOnly(_)))
        );
        assert!(p.ownership().is_none());
        resolved(&source.replace(
            "return identity(identity(u64::SIZE));",
            "let copy=identity(identity(u64::SIZE));return copy;",
        ));
    }

    #[test]
    fn a_constant_return_cannot_be_substituted_by_a_fresh_owned_result() {
        let mut p =
            typed(r#"const TEXT:str="hello";fn get()str{return TEXT;}fn main(){let text=get();}"#);
        let errors = OwnershipAnalyzer::new().resolve(&mut p).unwrap_err();
        assert!(errors.iter().any(|e| matches!(&e.error,
            ValidationError::ImplementationGap(message) if message.contains("constant return lacks its original caller operand")
        )), "{errors:?}");
        assert!(p.ownership().is_none());
    }
}
