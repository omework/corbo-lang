//! Final backend handoff construction.
//!
//! This pass consumes a physically planned program and only packages facts
//! that were already resolved by semantic analysis, rule verification and
//! memory planning. It does not inspect source syntax or resolve names/types.

use crate::{memory_plan, post_ast::*};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoweringPreparationError {
    InvalidMemoryPlan(String),
    MissingEntryBody(FunctionInstanceId),
    MissingLayout(TypeId),
    MissingAsyncSlotValue { body: BodyId, binding: BindingId },
    MissingRuntimeBinding(IntrinsicId),
}

pub fn prepare(planned: PlannedPostAst) -> Result<LoweringReadyPostAst, Vec<LoweringPreparationError>> {
    let mut errors = memory_plan::validate(&planned)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|error| LoweringPreparationError::InvalidMemoryPlan(error.0))
        .collect::<Vec<_>>();
    let post = &planned.checked_flow.semantics.semantics.post_ast;
    if let Some(entry) = post.entry_point {
        if post.declarations.instances[entry.0 as usize].body.is_none() {
            errors.push(LoweringPreparationError::MissingEntryBody(entry));
        }
    }
    let layout_by_type = planned
        .layouts
        .layouts
        .iter()
        .map(|layout| (layout.ty, layout.id))
        .collect::<HashMap<_, _>>();

    let mut frames = vec![];
    for frame in &post.async_frames {
        let Some(&layout) = layout_by_type.get(&frame.state_type) else {
            errors.push(LoweringPreparationError::MissingLayout(frame.state_type));
            continue;
        };
        let physical_layout = &planned.layouts.layouts[layout.0 as usize];
        let Some(state_offset) = physical_layout
            .fields
            .iter()
            .find(|field| field.field == frame.state_field)
            .map(|field| field.byte_offset)
        else {
            errors.push(LoweringPreparationError::MissingLayout(frame.state_type));
            continue;
        };
        let live = frame
            .suspensions
            .iter()
            .flat_map(|id| &post.execution.suspensions[id.0 as usize].live_values)
            .copied()
            .collect::<HashSet<_>>();
        let mut saved = vec![];
        for slot in &frame.slots {
            let value = live.iter().copied().find(|value| {
                matches!(
                    post.values.entries[value.0 as usize].definition,
                    ValueDefinition::Parameter(binding) if binding == slot.binding
                ) || matches!(
                    post.values.provenance[post.values.entries[value.0 as usize].provenance.0 as usize].kind,
                    ProvenanceKind::Binding(binding) if binding == slot.binding
                )
            });
            // The semantic frame is deliberately conservative and contains
            // every body binding. Only bindings proven live at a suspension
            // become saved state. Non-live slots need no lowering entry.
            let Some(value) = value else { continue; };
            saved.push(SavedStateValue {
                value,
                field: slot.field,
                byte_offset: physical_layout
                    .fields
                    .iter()
                    .find(|field| field.field == slot.field)
                    .map(|field| field.byte_offset)
                    .expect("async fields are members of the planned state type"),
                dependencies: post.values.entries[value.0 as usize].dependencies,
            });
        }
        let transitions = frame
            .suspensions
            .iter()
            .enumerate()
            .flat_map(|(index, suspension)| {
                let point = &post.execution.suspensions[suspension.0 as usize];
                std::iter::once(&point.resumptions.first)
                    .chain(&point.resumptions.rest)
                    .map(move |resume| AsyncTransition {
                        suspension: *suspension,
                        resume: resume.moment,
                        discriminant: index as u64 + 1,
                    })
            })
            .collect();
        frames.push(AsyncFrameLayout {
            body: frame.body,
            ty: frame.state_type,
            layout,
            state_field: frame.state_field,
            state_offset,
            completed_discriminant: frame.suspensions.len() as u64 + 1,
            saved,
            transitions,
        });
    }

    let mut operands = vec![];
    let mut seen_operands = HashSet::new();
    for body in &post.bodies {
        for operation in &body.operations {
            let foreign_operands: &[ForeignOperand] = match operation {
                Operation::ForeignC(operation) => &operation.operands,
                Operation::ForeignCpp(operation) => &operation.operands,
                Operation::ForeignAssembly(operation) => &operation.operands,
                _ => continue,
            };
            let region = match operation {
                Operation::ForeignC(operation) => operation.region,
                Operation::ForeignCpp(operation) => operation.region,
                Operation::ForeignAssembly(operation) => operation.region,
                _ => unreachable!(),
            };
            for operand in foreign_operands {
                if !seen_operands.insert(operand.id) {
                    continue;
                }
                let Some(&layout) = layout_by_type.get(&operand.ty) else {
                    errors.push(LoweringPreparationError::MissingLayout(operand.ty));
                    continue;
                };
                operands.push(ForeignOperandLayout {
                    operand: operand.id,
                    region,
                    value: operand.value,
                    layout,
                });
            }
        }
    }

    let used_intrinsics = post
        .bodies
        .iter()
        .flat_map(|body| &body.operations)
        .filter_map(|operation| match operation {
            Operation::IntrinsicCall(call) => Some(call.target),
            _ => None,
        })
        .collect::<HashSet<_>>();
    let runtime = RuntimeBindings { entries: vec![] };
    for intrinsic in used_intrinsics {
        if !runtime.entries.iter().any(|entry| entry.intrinsic == intrinsic) {
            errors.push(LoweringPreparationError::MissingRuntimeBinding(intrinsic));
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    let reachable_functions = reachable_functions(post);
    Ok(LoweringReadyPostAst {
        foreign: ForeignEmissionPlan {
            regions: post.foreign_regions.clone(),
            operands,
        },
        async_states: AsyncStatePlan { frames },
        runtime,
        reachable_functions,
        planned,
    })
}

fn reachable_functions(post: &PostAst) -> Vec<FunctionInstanceId> {
    let Some(entry) = post.entry_point else { return vec![]; };
    let mut pending = vec![entry];
    let mut seen = HashSet::new();
    while let Some(function) = pending.pop() {
        if !seen.insert(function) { continue; }
        let Some(body) = post.declarations.instances[function.0 as usize].body else { continue; };
        for operation in &post.bodies[body.0 as usize].operations {
            match operation {
                Operation::DirectCall(call) => pending.push(call.target),
                Operation::ExternalCall(call) => pending.push(call.target.function),
                Operation::MethodCall(call) => if let MethodTarget::Concrete(target) = call.target.target { pending.push(target); },
                Operation::CreateFuture(future) => pending.push(future.function),
                Operation::AwaitValue(awaited) => if let AwaitProtocol::GeneratedFuture { function, .. } = awaited.protocol.protocol { pending.push(function); },
                Operation::CreateClosure(closure) => if let Some(target) = post.contracts.captures[closure.captures.0 as usize].call { pending.push(target); },
                Operation::NativeOperation(native) => match native.kind {
                    NativeOperationKind::FunctionItem(target) => pending.push(target),
                    NativeOperationKind::RuntimeLaunch { function, .. } => pending.push(function),
                    _ => {}
                },
                Operation::DiscardResult(drop) | Operation::DropValue(DropValue { destructor: drop, .. }) => {
                    let destructor = match operation { Operation::DiscardResult(value) => value.destructor, Operation::DropValue(value) => value.destructor, _ => unreachable!() };
                    pending.push(post.contracts.destructors[destructor.0 as usize].hook);
                }
                _ => {}
            }
        }
    }
    let mut result = seen.into_iter().collect::<Vec<_>>();
    result.sort_by_key(|function| function.0);
    result
}
