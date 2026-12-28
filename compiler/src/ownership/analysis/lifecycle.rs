//! Prepare the two forms of required work for the shared finalizer.
//! The property is resolved once per concrete type. No spelling, provider
//! name or user-defined method pattern determines the destruction contract.
use super::*;

pub(super) fn prepare(
    program: &Program,
    types: &TypeTable,
    effects: &mut EffectTable,
    slots: &HashMap<BodyKey, usize>,
) -> Result<(), (NodeId, NodeId, ValidationError)> {
    if program.signatures().required.is_empty() {
        return Ok(());
    }

    for (ty, desc) in types.iter() {
        let Type::Struct { symbol, arguments } = desc else {
            continue;
        };
        if dependent(types, ty) {
            continue;
        }
        let owner = program.symbols().symbol(*symbol).unwrap();
        let Some(method) = owner
            .member_scope
            .and_then(|scope| program.signatures().required.get(&scope))
            .and_then(|s| program.signature(*s))
        else {
            continue;
        };
        let key = super::super::effects::callable_key(
            program,
            method.declaration,
            owner
                .generic_parameters
                .iter()
                .copied()
                .zip(arguments.iter().copied()),
        );
        if method.parameters.is_empty() {
            if !effects.entries.contains_key(&key) {
                return Err((
                    method.declaration,
                    method.header,
                    lowering::gap("missing concrete required operation"),
                ));
            }
            prefix(program, types, effects, slots, ty, key)
                .map_err(|error| (method.declaration, method.header, error))?;
        } else {
            effects.explicit_required.insert(ty, key);
        }
    }
    Ok(())
}

/// Reuse the type's normal cleanup entry, including finalization of nested
/// fields, suspended frames and active enum payloads. Both possible entry
/// points have the same self and storage ABI. A type without a user-written
/// clean gets a unit-returning epilogue identified by its property syntax.
fn prefix(
    program: &Program,
    types: &TypeTable,
    effects: &mut EffectTable,
    slots: &HashMap<BodyKey, usize>,
    ty: TypeId,
    required: BodyKey,
) -> Result<(), ValidationError> {
    let method = program.signature_of(required.declaration).unwrap();
    let node = program
        .node(method.header)
        .and_then(|n| {
            n.as_any()
                .downcast_ref::<crate::ast::MethodHeaderDefinition>()
        })
        .and_then(|h| h.properties.as_ref()?.node_id)
        .ok_or_else(|| lowering::gap("missing required operation source"))?;
    let operation = effects.get(&required).unwrap();
    let receiver = operation.parameters[0].clone();
    let contract = receiver.contract;
    let key = if let Some(key) = effects.cleanups.get(&ty) {
        key.clone()
    } else {
        let key = BodyKey {
            declaration: node,
            arguments: required.arguments.clone(),
        };
        let end = BlockId(0);
        let unit = types
            .iter()
            .find_map(|(id, t)| matches!(t, Type::Unit).then_some(id))
            .ok_or_else(|| lowering::gap("missing cleanup unit type"))?;
        let body = CallableEffects {
            key: key.clone(),
            parameter_scope: operation.parameter_scope,
            parameters: vec![receiver],
            return_type: unit,
            return_contract: Some(Default::default()),
            is_async: false,
            captures: vec![],
            graph: FlowGraph {
                entry: end,
                blocks: vec![FlowBlock {
                    instructions: vec![],
                    terminator: Terminator::Exit {
                        unwind: 1,
                        value: None,
                    },
                }],
            },
            origins: HashMap::from([(end, node)]),
        };
        effects.entries.insert(key.clone(), Arc::new(body));
        effects
            .by_declaration
            .entry(node)
            .or_default()
            .push(key.clone());
        effects
            .rhs_mutations
            .insert(key.clone(), Default::default());
        effects.places.insert(key.clone(), Default::default());
        effects.cleanups.insert(ty, key.clone());
        key
    };
    let code = Arc::make_mut(effects.entries.get_mut(&key).unwrap());
    let input = SlotId(slots.get(&key).copied().unwrap_or(1));
    let output = SlotId(input.0 + 1);
    let source = Place::whole(code.parameters[0].slot);
    let entry = BlockId(code.graph.blocks.len());
    let op = |instruction| LocatedInstruction { node, instruction };
    code.graph.blocks.push(FlowBlock {
        instructions: vec![
            op(FlowInstruction::Bind {
                slot: input,
                origin: LabelOrigin::Temporary(node),
                value: ValueInit::Acquire { source, contract },
            }),
            op(FlowInstruction::Invoke {
                callee: required.clone(),
                arguments: vec![Place::whole(input)],
                descriptor: None,
                output,
                cleanup: vec![input],
            }),
            op(FlowInstruction::Finalize(Place::whole(output))),
        ],
        terminator: Terminator::Jump(Edge::direct(code.graph.entry)),
    });
    code.graph.entry = entry;
    code.origins.insert(entry, node);
    effects.required_prefixes.insert(key, required);
    Ok(())
}

/// One proof domain per body. A completion is usable only after its call
/// and on guards that actually reached the call. Definitive transfers and
/// restitution preserve the address identity. A replacement has a new one.
#[derive(Default)]
struct Completions(HashMap<AddressId, Vec<(usize, Vec<GuardId>)>>);

impl Completions {
    fn record(&mut self, storage: AddressId, point: usize, terms: &[GuardId]) -> bool {
        let facts = self.0.entry(storage).or_default();
        if facts.iter().any(|(at, when)| *at == point && when == terms) {
            return false;
        }
        facts.push((point, terms.to_vec()));
        true
    }

    fn covers(
        &self,
        proof: &GuardedBodyProof,
        storage: AddressId,
        point: usize,
        when: &[GuardId],
    ) -> bool {
        let Some(facts) = self.0.get(&storage) else {
            return false;
        };
        let guards = facts
            .iter()
            .filter(|(at, _)| *at <= point)
            .map(|(_, terms)| terms.clone())
            .collect::<Vec<_>>();
        proof
            .resources
            .guards
            .all_imply_any_terms(when, &guards)
            .unwrap_or(false)
    }
}

/// Discharge argument-requiring calls after linking the normal level proofs.
/// Never assume that checking an isolated formal amounts to destroying an
/// actual value. A helper can satisfy an obligation or receive it satisfied.
pub(super) fn check_explicit(
    effects: &EffectTable,
    bodies: &HashMap<BodyKey, BodyOwnership>,
    bindings: &[ResolvedCallProofBinding],
) -> Result<(), (BodyKey, NodeId, ValidationError)> {
    if effects.explicit_required.is_empty() {
        return Ok(());
    }
    let methods = effects.explicit_required.values().collect::<HashSet<_>>();
    let mut done: HashMap<_, _> = bodies.keys().map(|k| (k, Completions::default())).collect();
    // Facts grow monotonically over existing call edges and return witnesses.
    // A recursive cycle with no actual call supplies no evidence.
    loop {
        let mut changed = false;
        let mut entries: HashMap<(&BodyKey, AddressId), bool> = HashMap::new();
        for binding in bindings {
            let call = &binding.call;
            let callee = &bodies[&call.callee].proof;
            let caller = &bodies[&call.caller].proof;
            let point = call.entry.point.ordinal();
            for region in &binding.input_regions {
                let explicit = methods.contains(&call.callee)
                    && region.input.parameter == 0
                    && region.input.path.is_empty();
                let returned = !callee
                    .resources
                    .guards
                    .is_false(callee.continuing)
                    .unwrap_or(true)
                    && done[&call.callee].covers(
                        callee,
                        region.formal_storage,
                        usize::MAX,
                        &[callee.continuing],
                    );
                for actual in &region.actuals {
                    let BoundValue::Owned { storage, .. } = actual.value else {
                        continue;
                    };
                    let mut terms = actual.condition.terms().to_vec();
                    terms.push(call.source.when);
                    let before = done[&call.caller].covers(caller, storage, point, &terms);
                    *entries
                        .entry((&call.callee, region.formal_storage))
                        .or_insert(true) &= before;
                    if explicit || returned {
                        changed |=
                            done.get_mut(&call.caller)
                                .unwrap()
                                .record(storage, point + 1, &terms);
                    }
                }
            }
            // Independent result storage has one caller binding even when
            // several distinct construction paths can have produced it.
            let mut outputs = HashMap::new();
            for output in &binding.output_regions {
                let BoundValue::Owned { storage, .. } = output.formal.value else {
                    continue;
                };
                let completed = done[&call.callee].covers(
                    callee,
                    storage,
                    output.callee_event.point.ordinal(),
                    output.formal.condition.terms(),
                );
                for (event, actual) in &output.actuals {
                    if let BoundValue::Owned { storage, .. } = actual.value {
                        *outputs
                            .entry((storage, event.point.ordinal(), actual.condition.terms()))
                            .or_insert(true) &= completed;
                    }
                }
            }
            for ((storage, at, terms), complete) in outputs {
                if complete {
                    changed |= done
                        .get_mut(&call.caller)
                        .unwrap()
                        .record(storage, at, terms);
                }
            }
        }
        for ((key, storage), complete) in entries {
            if complete {
                changed |= done.get_mut(key).unwrap().record(storage, 0, &[]);
            }
        }
        if !changed {
            break;
        }
    }
    for (key, body) in bodies {
        for step in &body.proof.steps {
            for (node, action) in body.proof.regional_actions(step) {
                if action.kind == ActionKind::Clean
                    && let Some(method) = effects.explicit_required.get(&action.ty)
                    && !done[key].covers(
                        &body.proof,
                        action.region,
                        action.point.ordinal(),
                        action.when.terms(),
                    )
                {
                    return Err((
                        key.clone(),
                        node,
                        ValidationError::MissingRequired(method.declaration),
                    ));
                }
            }
        }
    }
    Ok(())
}
