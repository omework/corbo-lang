//! Scope bounds use the same guarded call equations as reads and writes.
//! The receiver remains usable. Only ending it while its result survives
//! violates this constraint. No extra owner or restitution link is created.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    LimitsResult,
    EndsInput,
}

/// A helper can replace its input on a path hidden behind a local choice.
/// That possibility can rule out a use, but cannot prove a result is dead.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum End {
    Destruction,
    PossibleReplacement,
}

#[derive(Default)]
struct Body {
    // All guards are in the shared equation arena, including after substitution.
    inputs: BTreeMap<(InputRegion, Effect), GuardId>,
    exits: HashMap<AddressId, GuardId>,
    ends: HashMap<AddressId, HashMap<(EvolvingFlowMode, usize, End), GuardId>>,
    limits: HashMap<(usize, AddressId, AddressId), GuardId>,
}

fn merge(eq: &mut Equations, slot: &mut GuardId, guard: GuardId) -> Result<bool, ValidationError> {
    let old = *slot;
    *slot = eq.arena.or(old, guard).map_err(guard_error)?;
    Ok(*slot != old)
}

impl Body {
    fn require(
        &mut self,
        eq: &mut Equations,
        key: &BodyKey,
        input: InputRegion,
        effect: Effect,
        guard: GuardId,
    ) -> Result<bool, ValidationError> {
        let guard = eq.project(key, guard)?;
        let slot = self
            .inputs
            .entry((input, effect))
            .or_insert(eq.arena.falsehood());
        merge(eq, slot, guard)
    }

    fn end(
        &mut self,
        eq: &mut Equations,
        storage: AddressId,
        mode: &EvolvingFlowMode,
        at: usize,
        kind: End,
        guard: GuardId,
    ) -> Result<(), ValidationError> {
        let slot = self
            .ends
            .entry(storage)
            .or_default()
            .entry((mode.clone(), at, kind))
            .or_insert(eq.arena.falsehood());
        merge(eq, slot, guard)?;
        Ok(())
    }

    // Only the result actually carried through an exit can pass a receiver
    // limit on to another caller. An unrelated local use contributes nothing.
    fn bind(
        &mut self,
        eq: &mut Equations,
        caller: &GuardedBodyProof,
        call: &CallProofBinding,
        receiver: AddressId,
        under: GuardId,
    ) -> Result<GuardId, ValidationError> {
        let mut forwarded = eq.arena.falsehood();
        for event in &call.results {
            for (path, member, result) in call_proof_binding::result_regions(caller, event)? {
                if !path.is_empty() || member.is_some() {
                    continue;
                }
                let BoundValue::Owned { storage, .. } = result.value else {
                    continue;
                };
                let guard = eq.terms(caller, result.condition.terms())?;
                let live = eq.arena.and(under, guard).map_err(guard_error)?;
                let slot = self
                    .limits
                    .entry((call.invocation, receiver, storage))
                    .or_insert(eq.arena.falsehood());
                merge(eq, slot, live)?;
                if let Some(&exit) = self.exits.get(&storage) {
                    let returned = eq.arena.and(live, exit).map_err(guard_error)?;
                    merge(eq, &mut forwarded, returned)?;
                }
            }
        }
        Ok(forwarded)
    }

    fn verify(
        &self,
        eq: &mut Equations,
        start: usize,
        receiver: AddressId,
        result: AddressId,
        live: GuardId,
    ) -> Result<(), ValidationError> {
        for ((mode, at, _), &end) in self.ends.get(&receiver).into_iter().flatten() {
            if *at < start {
                continue;
            }
            let conflict = eq.arena.and(live, end).map_err(guard_error)?;
            if eq.arena.is_false(conflict).map_err(guard_error)? {
                continue;
            }
            let mut finished = eq.arena.falsehood();
            for ((path, before, kind), &done) in self.ends.get(&result).into_iter().flatten() {
                // Cancellation of a suspended body cannot authorize a later
                // normal exit or cancellation of a different suspension.
                if *kind == End::Destruction
                    && before <= at
                    && (path == mode || *path == EvolvingFlowMode::Running)
                {
                    merge(eq, &mut finished, done)?;
                }
            }
            if !eq.arena.implies(conflict, finished).map_err(guard_error)? {
                return Err(ValidationError::ScopedEscape);
            }
        }
        Ok(())
    }
}

pub(super) struct Requirements<'a> {
    program: &'a Program,
    bodies: &'a HashMap<BodyKey, BodyOwnership>,
    facts: HashMap<BodyKey, Body>,
    enabled: bool,
}

impl<'a> Requirements<'a> {
    pub(super) fn new(program: &'a Program, bodies: &'a HashMap<BodyKey, BodyOwnership>) -> Self {
        let enabled = bodies.values().any(|body| {
            body.proof
                .calls
                .iter()
                .any(|call| scoped_method(program, &call.key))
        });
        Self {
            program,
            bodies,
            facts: HashMap::new(),
            enabled,
        }
    }

    pub(super) fn register(
        &mut self,
        eq: &mut Equations,
        body: &BodyOwnership,
        ids: &OwnershipIdentities,
    ) -> Result<(), ValidationError> {
        if !self.enabled {
            return Ok(());
        }
        let proof = &body.proof;
        let key = &proof.key;
        let facts = self.facts.entry(key.clone()).or_default();
        if scoped_method(self.program, key) {
            // Ordinary scoped results depend on the receiver itself. A
            // verified peer instead depends on the receiver's acquisition.
            // Keep the very same end-before-use and replacement checks on
            // that storage, including across forwarding calls.
            let receiver = verified_peer_limit(body)?.unwrap_or(InputRegion {
                parameter: 0,
                path: vec![],
            });
            facts
                .inputs
                .insert((receiver, Effect::LimitsResult), eq.arena.truth());
        }
        for &event in &proof.root_returns {
            let exit = ProofEventRef {
                event,
                point: proof.events[event].point,
            };
            for (_, _, value) in call_proof_binding::result_regions(proof, &exit)? {
                if let BoundValue::Owned { storage, .. } = value.value {
                    let guard = eq.terms(proof, value.condition.terms())?;
                    let slot = facts.exits.entry(storage).or_insert(eq.arena.falsehood());
                    merge(eq, slot, guard)?;
                }
            }
        }
        // Each action keeps its own coordinate, including cancellation.
        // Its saved region guard already includes the action's reach.
        for &index in proof.destructions.iter() {
            let event = &proof.events[index];
            let GuardedWitness::Action(action) = &event.witness else {
                return Err(lowering::gap("invalid destruction witness"));
            };
            debug_assert_eq!(action.kind, ActionKind::Destroy);
            let point = &proof.resources.points[event.point.ordinal()].source;
            for &(when, storage) in &action.region {
                let guard = eq.terms(proof, &[point.when, action.when, when])?;
                facts.end(
                    eq,
                    storage,
                    &point.mode,
                    event.point.ordinal(),
                    End::Destruction,
                    guard,
                )?;
                if let Some(origin) = proof.entry.physical_input_origin(ids, storage)
                    && !body.effects.parameters[origin.parameter].contract.retain
                {
                    facts.require(eq, key, origin, Effect::EndsInput, guard)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn apply(
        &mut self,
        eq: &mut Equations,
        binding: &ResolvedCallProofBinding,
        caller: &GuardedBodyProof,
        callee: &GuardedBodyProof,
        ids: &OwnershipIdentities,
    ) -> Result<bool, ValidationError> {
        if !self.enabled {
            return Ok(false);
        }
        let requirements = self.facts[&callee.key].inputs.clone();
        let facts = self.facts.get_mut(&caller.key).unwrap();
        let call = &binding.call;
        let mut changed = false;
        for ((input, effect), guard) in requirements {
            let guard = eq.apply(binding, caller, callee, guard)?;
            let region = region_binding(binding, &input)
                .ok_or_else(|| lowering::gap("missing scoped input binding"))?;
            if effect == Effect::LimitsResult && input.path.contains(&Component::Target) {
                if region.input != input || region.actuals.is_empty() {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
                let coverage = region
                    .actuals
                    .iter()
                    .map(|a| a.condition.terms().to_vec())
                    .collect::<Vec<_>>();
                if !caller
                    .resources
                    .guards
                    .all_imply_any_terms(&[call.source.when], &coverage)
                    .map_err(guard_error)?
                {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
            }
            for actual in &region.actuals {
                let BoundValue::Owned { storage, .. } = actual.value else {
                    continue;
                };
                let active = eq.terms(caller, actual.condition.terms())?;
                let under = eq.arena.and(active, guard).map_err(guard_error)?;
                if eq.arena.is_false(under).map_err(guard_error)? {
                    continue;
                }
                let propagated = match effect {
                    Effect::LimitsResult => facts.bind(eq, caller, call, storage, under)?,
                    Effect::EndsInput => {
                        facts.end(
                            eq,
                            storage,
                            &call.source.mode,
                            call.entry.point.ordinal(),
                            End::PossibleReplacement,
                            under,
                        )?;
                        under
                    }
                };
                if !eq.arena.is_false(propagated).map_err(guard_error)?
                    && let Some(mut origin) = caller.entry.physical_input_origin(ids, storage)
                {
                    origin
                        .path
                        .extend_from_slice(&input.path[region.input.path.len()..]);
                    changed |= facts.require(eq, &caller.key, origin, effect, propagated)?;
                }
            }
        }
        Ok(changed)
    }

    pub(super) fn verify(self, eq: &mut Equations) -> Result<(), Failure> {
        for (key, facts) in &self.facts {
            let proof = &self.bodies[key].proof;
            for (&(invocation, receiver, result), &live) in &facts.limits {
                let call = &proof.calls[invocation];
                facts
                    .verify(
                        eq,
                        proof.events[call.entry].point.ordinal(),
                        receiver,
                        result,
                        live,
                    )
                    .map_err(|error| (key.clone(), call.source.node, error))?;
            }
        }
        Ok(())
    }
}

/// Establish that every result is a peer of the same type and carries
/// exactly the receiver's existing external binding at the same field.
/// A declared clause alone is insufficient. Other methods keep the
/// receiver limit, including methods returning a different guard type.
fn verified_peer_limit(body: &BodyOwnership) -> Result<Option<InputRegion>, ValidationError> {
    let code = &body.effects;
    if code.return_contract.as_ref().and_then(|c| c.inherits) != Some(0)
        || !code
            .parameters
            .first()
            .is_some_and(|p| p.contract.read && p.ty == code.return_type)
    {
        return Ok(None);
    }
    let proof = &body.proof;
    let mut targets = proof.entry.origins.iter().filter(|(_, r)| {
        r.parameter == 0 && matches!(r.path.as_slice(), [Component::Field(_), Component::Target])
    });
    let Some((&address, input)) = targets.next() else {
        return Ok(None);
    };
    if targets.next().is_some() || proof.root_returns.is_empty() {
        return Ok(None);
    }
    let resources = &proof.resources;
    let guards = &resources.guards;
    for &event in &proof.root_returns {
        let exit = &proof.events[event];
        let GuardedWitness::Return {
            when, positions, ..
        } = &exit.witness
        else {
            return Err(ValidationError::InvalidAddressOrigin);
        };
        let mut coverage = vec![];
        for (under, root) in positions {
            let mut field = root.clone();
            field.path.push(input.path[0]);
            for (at, &origin) in resources
                .locations
                .at(guards, &field, exit.point, *when)
                .map_err(|_| ValidationError::InvalidAddressOrigin)?
            {
                if origin != address {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
                coverage.push(vec![*under, at]);
            }
        }
        if !guards
            .all_imply_any_terms(&[*when], &coverage)
            .map_err(guard_error)?
        {
            return Err(ValidationError::InvalidAddressOrigin);
        }
    }
    Ok(Some(input.clone()))
}

fn scoped_method(program: &Program, key: &BodyKey) -> bool {
    program
        .signature_of(key.declaration)
        .is_some_and(|s| s.receiver.is_some() && s.return_contract.caller_scoped)
}
