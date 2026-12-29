//! Relational discharge of saved access requirements. Each local body is
//! checked once. This solver substitutes Boolean entry facts at call edges;
//! it never interprets an instruction, changes an owner stack, or forms worlds.
use super::*;
mod scoped;
use std::collections::{BTreeMap, BTreeSet};

fn guard_error(error: GuardError) -> ValidationError {
    lowering::gap(&format!("invalid guarded boundary equation: {error:?}"))
}

type Failure = (BodyKey, NodeId, ValidationError);

#[derive(Default)]
struct Equations {
    arena: GuardArena,
    variables: HashMap<BodyKey, HashMap<PredicateId, GuardId>>,
    inputs: HashMap<BodyKey, BTreeSet<PredicateId>>,
}

impl Equations {
    fn import(
        &mut self,
        body: &GuardedBodyProof,
        guard: GuardId,
    ) -> Result<GuardId, ValidationError> {
        body.resources
            .guards
            .bind_equation_variables(
                &mut self.arena,
                guard,
                self.variables.entry(body.key.clone()).or_default(),
            )
            .map_err(guard_error)
    }

    fn terms(
        &mut self,
        body: &GuardedBodyProof,
        terms: &[GuardId],
    ) -> Result<GuardId, ValidationError> {
        let mut out = self.arena.truth();
        for &term in terms {
            let term = self.import(body, term)?;
            out = self.arena.and(out, term).map_err(guard_error)?;
        }
        Ok(out)
    }

    /// Reuse the loop's original guarded boundaries. A local sequence
    /// born anew in every iteration has no storage across this edge.
    fn check_growth(
        &mut self,
        caller: &GuardedBodyProof,
        point: StoragePointId,
        storage: AddressId,
        under: GuardId,
    ) -> Result<(), ValidationError> {
        let saved = &caller.resources;
        for closure in &caller.loop_closures {
            let edge = &closure.equation;
            if !(edge.entry.ordinal()..edge.reentry.ordinal()).contains(&point.ordinal()) {
                continue;
            }
            for position in saved.storage_positions.get(&storage).into_iter().flatten() {
                let mut live = under;
                for boundary in [edge.entry, edge.reentry] {
                    let mut present = self.arena.falsehood();
                    for (reach, address) in saved
                        .storage
                        .at(&saved.guards, position, boundary, edge.when)
                        .map_err(|error| {
                            lowering::gap(&format!("invalid loop storage: {error:?}"))
                        })?
                    {
                        if *address == storage {
                            let reach = self.import(caller, reach)?;
                            present = self.arena.or(present, reach).map_err(guard_error)?;
                        }
                    }
                    live = self.arena.and(live, present).map_err(guard_error)?;
                }
                if !self.arena.is_false(live).map_err(guard_error)? {
                    return Err(lowering::gap(
                        "repeated sequence insertion requires a finite contents summary; no proof published",
                    ));
                }
            }
        }
        Ok(())
    }

    fn project(&mut self, key: &BodyKey, guard: GuardId) -> Result<GuardId, ValidationError> {
        let keep = &self.inputs[key];
        let remove = self
            .arena
            .support(guard)
            .map_err(guard_error)?
            .into_iter()
            .filter(|p| !keep.contains(p))
            .collect::<Vec<_>>();
        let mut result = guard;
        for variable in remove {
            result = self.arena.exists(result, variable).map_err(guard_error)?;
        }
        Ok(result)
    }

    /// Compute exists(locals, conjunction(terms)) without materializing a
    /// simultaneous equality between every caller and callee slot. A term
    /// waits at its first remaining local. Once that bucket is complete,
    /// no other term mentions the local, so it can be quantified exactly.
    fn project_call(
        &mut self,
        terms: Vec<GuardId>,
        locals: &BTreeSet<PredicateId>,
    ) -> Result<GuardId, GuardError> {
        let mut buckets = BTreeMap::new();
        let mut result = self.arena.truth();
        let mut terms = terms.into_iter();
        loop {
            let term = if let Some(term) = terms.next() {
                term
            } else if let Some((variable, joined)) = buckets.pop_first() {
                self.arena.exists(joined, variable)?
            } else {
                return Ok(result);
            };
            let support = self.arena.support(term)?;
            let target = match support.intersection(locals).next() {
                Some(&variable) => buckets.entry(variable).or_insert(self.arena.truth()),
                None => &mut result,
            };
            *target = self.arena.and(*target, term)?;
        }
    }

    /// Instantiate the callee's saved formal formula in a fresh equation
    /// namespace and bind its inputs jointly. Quantification removes only that
    /// invocation's local variables, preserving every caller correlation.
    fn apply(
        &mut self,
        binding: &ResolvedCallProofBinding,
        caller: &GuardedBodyProof,
        callee: &GuardedBodyProof,
        guard: GuardId,
    ) -> Result<GuardId, ValidationError> {
        let saved = self.arena.save_proof();
        let mut renamed = HashMap::new();
        let relation = saved
            .bind_equation_variables(&mut self.arena, guard, &mut renamed)
            .map_err(guard_error)?;
        let mut terms = vec![relation];
        for predicate in &binding.input_predicates {
            let formal = self.import(callee, predicate.formal)?;
            let saved = self.arena.save_proof();
            let formal = saved
                .bind_equation_variables(&mut self.arena, formal, &mut renamed)
                .map_err(guard_error)?;
            for actual in &predicate.actuals {
                let under = self.terms(caller, actual.condition.terms())?;
                let value = match actual.value {
                    ActualInputPredicate::Boolean(value) => self.import(caller, value)?,
                    ActualInputPredicate::Predecessor(SavedPredecessor::Definitive) => {
                        self.arena.truth()
                    }
                    ActualInputPredicate::Predecessor(_) => self.arena.falsehood(),
                    ActualInputPredicate::Constant(value) => {
                        if let Some(&known) = caller.resources.constant_values.get(&value) {
                            self.import(caller, known)?
                        } else {
                            // Unknown immutable contents are universally safe
                            // only if both possibilities satisfy the access.
                            self.arena.new_predicate()
                        }
                    }
                };
                let implication = self
                    .arena
                    .bind_when(under, formal, value)
                    .map_err(guard_error)?;
                terms.push(implication);
            }
        }
        let remove = renamed
            .values()
            .try_fold(BTreeSet::new(), |mut set, &guard| {
                set.extend(self.arena.support(guard).map_err(guard_error)?);
                Ok::<_, ValidationError>(set)
            })?;
        let result = self.project_call(terms, &remove).map_err(guard_error)?;
        let reach = self.import(caller, binding.call.source.when)?;
        self.arena.and(result, reach).map_err(guard_error)
    }
}

pub(super) fn close(
    program: &Program,
    effects: &EffectTable,
    types: &crate::types::TypeTable,
    bodies: &HashMap<BodyKey, BodyOwnership>,
    bindings: &[ResolvedCallProofBinding],
    ids: &OwnershipIdentities,
) -> Result<HashMap<BodyKey, BoundaryRequirements>, Failure> {
    let mut equations = Equations::default();
    // A selected receiver is a multiplexer. Give the selector decisions
    // earlier ranks than per-item contents in this solver's local arena.
    // Otherwise an ordered guard can split on every item's tag before it
    // knows which item the call actually uses.
    for binding in bindings {
        let caller = &bodies[&binding.call.caller].proof;
        let mut seen = std::collections::HashSet::new();
        for input in &binding.input_predicates {
            if input.actuals.len() < 2 {
                continue;
            }
            for actual in &input.actuals {
                for &guard in actual.condition.terms() {
                    if seen.insert(guard) {
                        equations.import(caller, guard).map_err(|why| {
                            (binding.call.caller.clone(), binding.call.source.node, why)
                        })?;
                    }
                }
            }
        }
    }
    let mut writes: HashMap<BodyKey, BTreeMap<InputRegion, GuardId>> = HashMap::new();
    let mut insertions = HashMap::new();
    let mut scopes = scoped::Requirements::new(program, bodies);
    for (key, body) in bodies {
        let result = (|| -> Result<_, ValidationError> {
            let mut input_variables = BTreeSet::new();
            for &guard in body
                .proof
                .entry
                .initial_booleans
                .values()
                .chain(body.proof.entry.input_modes.values())
                .chain(body.proof.entry.initial_alternatives.values())
            {
                let guard = equations.import(&body.proof, guard)?;
                input_variables.extend(equations.arena.support(guard).map_err(guard_error)?);
            }
            equations.inputs.insert(key.clone(), input_variables);
            scopes.register(&mut equations, body, ids)?;
            let mut local = BTreeMap::new();
            for (input, write, guard) in
                body.proof.input_access_requirements(ids, types, effects)?
            {
                if !write {
                    continue;
                }
                let guard = equations.import(&body.proof, guard)?;
                let guard = equations.project(key, guard)?;
                let old = local
                    .get(&input)
                    .copied()
                    .unwrap_or(equations.arena.falsehood());
                local.insert(input, equations.arena.or(old, guard).map_err(guard_error)?);
            }
            let mut growth = BTreeMap::new();
            for step in &body.proof.steps {
                if !matches!(
                    &step.operation,
                    Some(ProofOperation::Instruction(LocatedInstruction {
                        instruction: FlowInstruction::AppendSequence { .. },
                        ..
                    }))
                ) {
                    continue;
                }
                for (_, action) in body.proof.regional_actions(step) {
                    if action.kind != ActionKind::Mutate {
                        continue;
                    }
                    let Some(input) = body.proof.entry.input_origin(ids, action.region) else {
                        continue;
                    };
                    let guard = equations.terms(&body.proof, action.when.terms())?;
                    let guard = equations.project(key, guard)?;
                    let old = growth
                        .get(&input)
                        .copied()
                        .unwrap_or(equations.arena.falsehood());
                    growth.insert(input, equations.arena.or(old, guard).map_err(guard_error)?);
                }
            }
            insertions.insert(key.clone(), growth);
            Ok(local)
        })()
        .map_err(|error| (key.clone(), key.declaration, error))?;
        writes.insert(key.clone(), result);
    }
    // Only changed formulas requeue dependants. The ordinary convergence guard
    // remains in force; no requirement or call occurrence is discarded.
    let mut pending = bodies.keys().cloned().collect::<VecDeque<_>>();
    let mut queued = bodies.keys().cloned().collect::<HashSet<_>>();
    let mut changes = 0;
    while let Some(callee_key) = pending.pop_front() {
        queued.remove(&callee_key);
        for binding in bindings.iter().filter(|b| b.call.callee == callee_key) {
            let key = &binding.call.caller;
            let caller = &bodies[key].proof;
            let callee = &bodies[&callee_key].proof;
            let fail = |error| (key.clone(), binding.call.source.node, error);
            let requirements = writes[&callee_key]
                .iter()
                .map(|(input, guard)| (input.clone(), *guard, false))
                .chain(
                    insertions[&callee_key]
                        .iter()
                        .map(|(input, guard)| (input.clone(), *guard, true)),
                )
                .collect::<Vec<_>>();
            let mut changed = scopes.apply(&mut equations, binding, caller, callee, ids)
                .map_err(fail)?;
            for (input, guard, growth) in requirements {
                let guard = equations
                    .apply(binding, caller, callee, guard)
                    .map_err(fail)?;
                let region = region_binding(binding, &input)
                    .ok_or_else(|| fail(lowering::gap("missing guarded requirement input")))?;
                for actual in &region.actuals {
                    let under = equations
                        .terms(caller, actual.condition.terms())
                        .map_err(fail)?;
                    let under = equations
                        .arena
                        .and(under, guard)
                        .map_err(guard_error)
                        .map_err(fail)?;
                    if equations
                        .arena
                        .is_false(under)
                        .map_err(guard_error)
                        .map_err(fail)?
                    {
                        continue;
                    }
                    match &actual.value {
                        BoundValue::Constant(value) => {
                            return Err(fail(ValidationError::ConstantReadOnly(*value)));
                        }
                        BoundValue::Owned { position, storage } => {
                            if growth {
                                equations
                                    .check_growth(caller, binding.call.entry.point, *storage, under)
                                    .map_err(fail)?;
                            }
                            for (readonly, ()) in caller
                                .resources
                                .read
                                .at(
                                    &caller.resources.guards,
                                    position,
                                    binding.call.entry.point,
                                    binding.call.source.when,
                                )
                                .map_err(|e| {
                                    fail(lowering::gap(&format!(
                                        "invalid guarded restriction: {e:?}"
                                    )))
                                })?
                            {
                                let readonly = equations.import(caller, readonly).map_err(fail)?;
                                let conflict = equations
                                    .arena
                                    .and(under, readonly)
                                    .map_err(guard_error)
                                    .map_err(fail)?;
                                if !equations
                                    .arena
                                    .is_false(conflict)
                                    .map_err(guard_error)
                                    .map_err(fail)?
                                {
                                    let label =
                                        ids.owner_label(position.owner).ok_or_else(|| {
                                            fail(lowering::gap("missing guarded requirement owner"))
                                        })?;
                                    return Err(fail(ValidationError::ReadOnly(Region {
                                        label,
                                        path: position.path.clone(),
                                    })));
                                }
                            }
                            if let Some(mut origin) = caller.entry.input_origin(ids, *storage) {
                                origin
                                    .path
                                    .extend_from_slice(&input.path[region.input.path.len()..]);
                                let under = equations.project(key, under).map_err(fail)?;
                                let table = if growth { &mut insertions } else { &mut writes };
                                let old = table[key]
                                    .get(&origin)
                                    .copied()
                                    .unwrap_or(equations.arena.falsehood());
                                let new = equations
                                    .arena
                                    .or(old, under)
                                    .map_err(guard_error)
                                    .map_err(fail)?;
                                if new != old {
                                    table.get_mut(key).unwrap().insert(origin, new);
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            if changed {
                changes += 1;
                if changes > 4096 {
                    return Err(fail(lowering::gap(
                        "guarded requirement convergence limit exceeded; no proof published",
                    )));
                }
                if queued.insert(key.clone()) {
                    pending.push_back(key.clone());
                }
            }
        }
    }
    scopes.verify(&mut equations)?;
    let guards = equations.arena.save_proof();
    Ok(writes
        .into_iter()
        .map(|(key, writes)| {
            let formal_bindings = equations.variables.get(&key).cloned().unwrap_or_default();
            (
                key,
                BoundaryRequirements {
                    guards: guards.clone(),
                    writes,
                    formal_bindings,
                },
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_keeps_shared_and_conditional_input_correlations() {
        let mut eq = Equations::default();
        let a = &mut eq.arena;
        let x = a.new_predicate();
        let y = a.new_predicate();
        let left = a.new_predicate();
        let right = a.new_predicate();
        let guard = a.new_predicate();
        let locals = [x, y]
            .into_iter()
            .flat_map(|p| a.support(p).unwrap())
            .collect::<BTreeSet<_>>();
        let terms = vec![
            a.or(x, y).unwrap(),
            a.bind_when(guard, x, left).unwrap(),
            a.bind_when(a.truth(), y, right).unwrap(),
            a.bind_when(right, x, y).unwrap(),
        ];
        let mut reference = a.truth();
        for &term in &terms {
            reference = a.and(reference, term).unwrap();
        }
        for &local in &locals {
            reference = a.exists(reference, local).unwrap();
        }
        assert_eq!(eq.project_call(terms, &locals).unwrap(), reference);
    }

    #[test]
    fn unrelated_slot_bindings_do_not_form_a_cross_product() {
        let mut eq = Equations::default();
        let a = &mut eq.arena;
        let slots = (0..32).map(|_| a.new_predicate()).collect::<Vec<_>>();
        let locals = slots
            .iter()
            .flat_map(|&p| a.support(p).unwrap())
            .collect::<BTreeSet<_>>();
        let mut terms = vec![slots[0]];
        let first = a.new_predicate();
        for (i, slot) in slots.into_iter().enumerate() {
            let actual = if i == 0 { first } else { a.new_predicate() };
            terms.push(a.bind_when(a.truth(), slot, actual).unwrap());
        }
        let count = a.node_count();
        assert_eq!(eq.project_call(terms, &locals).unwrap(), first);
        assert!(eq.arena.node_count() - count < 256);
    }
}
