//! Scope and binding effects of direct field initialization. Only the
//! prepared call operands and structural paths participate in this pass.
use super::interfaces::{declares_input, inline_fields};
use super::*;

/// A directly installed call output and its actual inputs in the enclosing
/// constructor. Locals deliberately keep their own activation.
struct FieldInitializer<'a> {
    field: Component,
    callee: &'a BodyKey,
    arguments: Vec<&'a Place>,
    receiver: SlotId,
    node: NodeId,
}

fn field_initializers<'a>(
    code: &'a CallableEffects,
    forwarded: &HashSet<NodeId>,
) -> Vec<FieldInitializer<'a>> {
    let steps = || code.graph.blocks.iter().flat_map(|b| &b.instructions);
    let mut calls = HashMap::new();
    let mut inputs = HashMap::new();
    let mut receiver = None;
    for step in steps() {
        match &step.instruction {
            FlowInstruction::BeginInitialization(place) => receiver = Some(place.slot),
            FlowInstruction::Invoke {
                callee,
                arguments,
                output,
                ..
            } if forwarded.contains(&step.node) => {
                calls.insert(*output, (callee, arguments));
            }
            FlowInstruction::Bind {
                slot,
                value: ValueInit::Acquire { source, .. },
                ..
            } => {
                inputs.insert(*slot, source);
            }
            _ => {}
        }
    }
    let Some(receiver) = receiver else {
        return vec![];
    };
    steps()
        .filter_map(|step| {
            let FlowInstruction::Assign {
                target,
                source,
                effect: AssignmentEffect::Produced,
                ..
            } = &step.instruction
            else {
                return None;
            };
            let [Projection::Static(field)] = target.path.as_slice() else {
                return None;
            };
            if target.slot != receiver || !source.path.is_empty() {
                return None;
            }
            let &(callee, args) = calls.get(&source.slot)?;
            let arguments = args
                .iter()
                .map(|arg| inputs.get(&arg.slot).copied().unwrap_or(arg))
                .collect();
            Some(FieldInitializer {
                field: *field,
                callee,
                arguments,
                receiver,
                node: step.node,
            })
        })
        .collect()
}

/// Only immediate field constructors can contribute a field path. Resolve
/// inner constructors first so each call consumes an already prepared mapping.
pub(super) fn prepare(
    effects: &mut EffectTable,
    shapes: &mut ShapeTable,
    types: &TypeTable,
) -> Result<(), (NodeId, ValidationError)> {
    let mut pending = HashMap::new();
    for key in &effects.constructed_returns {
        let Some(sites) = effects.forwarded.get(key) else {
            continue;
        };
        let fields = field_initializers(&effects.entries[key], sites);
        if !fields.is_empty() {
            pending.insert(key, fields);
        }
    }
    while !pending.is_empty() {
        let ready = pending
            .iter()
            .filter_map(|(&k, fields)| {
                fields
                    .iter()
                    .all(|f| !pending.contains_key(f.callee))
                    .then_some(k)
            })
            .collect::<Vec<_>>();
        if ready.is_empty() {
            // An unbounded inline cycle cannot have a finite binding path.
            return Err((
                pending.keys().next().unwrap().declaration,
                ValidationError::InvalidAddressOrigin,
            ));
        }
        for key in ready {
            let code = &effects.entries[key];
            for init in pending.remove(key).unwrap() {
                let child = &effects.entries[init.callee];
                let field = init.field;
                let scoped = types.is_scoped(child.return_type)
                    || child
                        .return_contract
                        .as_ref()
                        .is_some_and(|c| c.caller_scoped);
                if scoped {
                    effects
                        .field_limits
                        .entry(key.clone())
                        .or_default()
                        .insert(vec![field]);
                } else if let Some(paths) = effects.field_limits.get(init.callee).cloned() {
                    for mut path in paths {
                        path.insert(0, field);
                        effects
                            .field_limits
                            .entry(key.clone())
                            .or_default()
                            .insert(path);
                    }
                }
                let Some(bindings) = effects.address_inputs.get(init.callee).cloned() else {
                    continue;
                };
                for (mut binding, index) in bindings {
                    let invalid = || (init.node, ValidationError::InvalidAddressOrigin);
                    let arg = init.arguments.get(index).ok_or_else(invalid)?;
                    binding.insert(0, field);
                    if arg.slot == init.receiver {
                        let source = arg
                            .path
                            .iter()
                            .map(|p| match p {
                                Projection::Static(c) => Ok(*c),
                                _ => Err(invalid()),
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        if source.is_empty() || source[0] == field {
                            return Err(invalid());
                        }
                        let paths = shapes
                            .internal_bindings
                            .entry(code.return_type)
                            .or_default();
                        if paths
                            .insert(binding, source.clone())
                            .is_some_and(|prior| prior != source)
                        {
                            return Err(invalid());
                        }
                    } else if let Some(input) = code.parameters.iter().position(|p| {
                        p.slot == arg.slot && !p.contract.retain && arg.path.is_empty()
                    }) {
                        if !declares_input(code, input) {
                            return Err(invalid());
                        }
                        let paths = effects.address_inputs.entry(key.clone()).or_default();
                        let receipt = (binding, input);
                        if !paths.contains(&receipt) {
                            paths.push(receipt)
                        }
                    }
                }
            }
        }
    }
    save_field_order(effects, shapes)?;
    if !shapes.internal_bindings.is_empty() {
        // Prefix both halves together when another object encloses the pair.
        let mut nested = Vec::new();
        for (ty, shape) in shapes.iter() {
            inline_fields(shape, types, |path, child| {
                if let Some(fields) = shapes.internal_bindings.get(&child) {
                    for (binding, target) in fields {
                        nested.push((ty, [path, binding].concat(), [path, target].concat()));
                    }
                }
            });
        }
        for (ty, binding, target) in nested {
            shapes
                .internal_bindings
                .entry(ty)
                .or_default()
                .insert(binding, target);
        }
    }
    Ok(())
}

/// Settle a field holding an acquisition before its target. Preserve reverse
/// declaration order wherever no dependency constrains it.
fn save_field_order(
    effects: &mut EffectTable,
    shapes: &ShapeTable,
) -> Result<(), (NodeId, ValidationError)> {
    for (&ty, bindings) in &shapes.internal_bindings {
        let mut remaining = shapes
            .get(ty)
            .unwrap()
            .children
            .keys()
            .copied()
            .collect::<Vec<_>>();
        let mut order = Vec::new();
        while !remaining.is_empty() {
            let Some(index) = remaining.iter().rposition(|c| {
                !bindings
                    .iter()
                    .any(|(binding, target)| target[0] == *c && remaining.contains(&binding[0]))
            }) else {
                let key = effects
                    .constructed_returns
                    .iter()
                    .find(|k| effects.entries[*k].return_type == ty)
                    .unwrap();
                return Err((key.declaration, ValidationError::InvalidAddressOrigin));
            };
            order.push(remaining.remove(index));
        }
        order.reverse();
        effects.field_order.insert(ty, order);
    }
    Ok(())
}
