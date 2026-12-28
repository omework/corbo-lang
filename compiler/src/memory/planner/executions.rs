//! A submission can keep an input and the returned execution alive beyond
//! the call site's scope. Decide this before emitting any reservation.
use super::*;
use crate::ownership::{CallableEffects, execution::FlowCode};
use crate::types::Type;

/// A consuming wait must postdominate the launch. A suspension before that
/// wait permits cancellation. Unknown paths and cycles default to independent
/// storage. A wait on a different dynamic invocation is never sufficient.
fn waited(code: &CallableEffects, plan: &BodyMemoryPlan, call: &CallStorage) -> bool {
    let Some(output) = call.output else {
        return false;
    };
    let mut waits = HashSet::new();
    for invocation in &plan.deferred_invocations {
        if invocation.context == plan.key && invocation.descriptor == output {
            waits.insert(invocation.point);
        }
    }
    if waits.is_empty() {
        return false;
    }
    let mut proven = HashSet::new();
    loop {
        let before = proven.len();
        for (i, block) in code.graph.blocks.iter().enumerate().rev() {
            let id = crate::ownership::BlockId(i);
            let successors = crate::ownership::flow_successors(&block.terminator);
            let mut sure = !successors.is_empty() && successors.iter().all(|b| proven.contains(b));
            for (j, statement) in block.instructions.iter().enumerate().rev() {
                if (id, j) == call.point {
                    if sure {
                        return true;
                    }
                    // Returning to this site starts another execution.
                    sure = false;
                } else if matches!(statement.instruction, FlowInstruction::Suspend) {
                    sure = false;
                } else if waits.contains(&(id, j)) && !code.is_async {
                    sure = true;
                }
            }
            if sure {
                proven.insert(id);
            }
        }
        if proven.len() == before {
            return false;
        }
    }
}

/// Follow the storage bindings as well as origins. A nested descriptor can
/// occupy a component of the result while its payload lives in a linked slot.
fn mark(plan: &mut BodyMemoryPlan, mut values: BTreeSet<AddressId>) -> BTreeSet<usize> {
    let mut inputs = BTreeSet::new();
    let mut roots = BTreeSet::new();
    loop {
        let before = (values.len(), roots.len());
        for (child, parent, _) in plan.storage.parent_relations() {
            if values.contains(&parent) {
                values.insert(child);
            }
        }
        for a in &values {
            if let Some(place) = plan.place(*a) {
                if let StorageBase::Input(i) = place.base {
                    inputs.insert(i);
                }
                if let Some(id) = reservation_base(place, &plan.addresses, &mut BTreeSet::new()) {
                    roots.insert(plan.roots[id.0]);
                }
            }
        }
        for r in &plan.reservations {
            let root = plan.roots[r.id.0];
            if values.contains(&r.witness)
                || roots.contains(&root)
                || r.owner.is_some_and(|id| roots.contains(&plan.roots[id.0]))
                || plan
                    .reservation_dependencies
                    .get(&r.id)
                    .is_some_and(|id| roots.contains(&plan.roots[id.0]))
            {
                roots.insert(root);
                values.insert(r.witness);
            }
        }
        for binding in &plan.owned_bindings {
            if values.contains(&binding.owner) {
                roots.insert(plan.roots[binding.reservation.0]);
            }
        }
        for result in &plan.deferred_results {
            if result.descriptors.iter().any(|a| values.contains(a)) {
                values.extend(result.inputs.values().flatten().copied());
                if let Some(id) = result.reservation {
                    roots.insert(plan.roots[id.0]);
                }
            }
        }
        if before == (values.len(), roots.len()) {
            break;
        }
    }
    plan.independent.extend(roots);
    inputs
}

pub(super) fn select(
    program: &Program,
    flow: &FlowCode,
    plans: &mut HashMap<BodyKey, BodyMemoryPlan>,
) {
    // Propagate placement requirements through helper calls. This only follows
    // resolved physical bindings, including forwarded arguments and results.
    let mut escaping = HashMap::<BodyKey, BTreeSet<usize>>::new();
    let mut changed = true;
    while changed {
        changed = false;
        for plan in plans.values_mut() {
            let mut values = BTreeSet::new();
            for call in &plan.calls {
                let Some(callee) = flow.get(&call.callee) else {
                    continue;
                };
                for (i, parameter) in callee.parameters.iter().enumerate() {
                    // Invoking an async body here drives a scheduled or local
                    // Future. Its creation was a Capture, not a submission.
                    let executable = !callee.is_async
                        && parameter.contract.retain
                        && parameter.contract.send
                        && matches!(
                            program.types().get(parameter.ty),
                            Some(Type::Future(_) | Type::Callable(_))
                        );
                    let forwarded = escaping
                        .get(&call.callee)
                        .is_some_and(|set| set.contains(&i));
                    if !executable && !forwarded {
                        continue;
                    }
                    if executable && waited(flow.get(&plan.key).unwrap(), plan, call) {
                        continue;
                    }
                    values.extend(call.inputs.get(i).into_iter().flatten().copied());
                    values.extend(call.output);
                    values.extend(
                        plan.reservations
                            .iter()
                            .filter(|r| r.calls.first() == Some(&call.node))
                            .map(|r| r.witness),
                    );
                }
            }
            if values.is_empty() {
                continue;
            }
            let required = escaping.entry(plan.key.clone()).or_default();
            let before = required.len();
            required.extend(mark(plan, values));
            changed |= required.len() != before;
        }
    }
}
