//! Named restitution origins follow existing predecessor links, including
//! masked anonymous intermediates. No source origin is invented for fresh values.
use super::access::{guard_error, invalid};
use super::*;

impl Engine<'_> {
    pub fn check_temporary_source_evolving(
        &self,
        state: &mut EvolvingScopeState,
        source: &Region,
    ) -> Result<(), ValidationError> {
        self.check_source_origin(state, source, None)
    }

    pub(super) fn check_source_origin(
        &self,
        state: &mut EvolvingScopeState,
        source: &Region,
        projection: Option<Component>,
    ) -> Result<(), ValidationError> {
        let when = state.reachable();
        if state.guards.is_false(when).map_err(guard_error)? {
            return Ok(());
        }
        let positions = self.resolve_evolving(state, source, false)?;
        for (under, position) in positions
            .guarded_values(&mut state.guards, when)
            .map_err(guard_error)?
        {
            let position = position.as_ref().unwrap();
            let mut origin = self.evolving_origin_when(state, position)?;
            // A signature may hold the input receipt on the result instead
            // of naming its payload. Follow that receipt only for a projection
            // whose producer must discharge this exact position requirement.
            if let Some(field) = projection
                && position.path.as_slice() == [field]
            {
                let mut carrier = position.clone();
                carrier.path.clear();
                // Returning a named enum as a whole gives its selected
                // component a home even after a prior selection was restored.
                let whole = self.evolving_origin_when(state, &carrier)?;
                origin = state.guards.or(origin, whole).map_err(guard_error)?;
                let mut members = vec![];
                state.enqueue_memberships(&carrier, under, &mut members)?;
                for (active, member) in members {
                    let linked = self.evolving_origin_when(state, &member)?;
                    // A joint receipt cannot use one named input to justify
                    // another input that has no restitution destination.
                    if !state.guards.implies(active, linked).map_err(guard_error)? {
                        return Err(ValidationError::NoRestitutionOrigin(source.clone()));
                    }
                    origin = state.guards.or(origin, active).map_err(guard_error)?;
                }
            }
            if !state.guards.implies(under, origin).map_err(guard_error)? {
                return Err(ValidationError::NoRestitutionOrigin(source.clone()));
            }
        }
        Ok(())
    }

    fn evolving_origin_when(
        &self,
        state: &mut EvolvingScopeState,
        source: &OwnershipPosition,
    ) -> Result<GuardId, ValidationError> {
        // Build the graph of distinct position relationships once. A conditional
        // diamond is two guarded edges into one node, not two copies of its tail.
        let mut pending = vec![source.clone()];
        let mut seeds = HashMap::new();
        let mut dependents: HashMap<OwnershipPosition, HashMap<OwnershipPosition, GuardId>> =
            HashMap::new();
        while let Some(position) = pending.pop() {
            if seeds.contains_key(&position) {
                continue;
            }
            let when = state.position_present_when(&position).map_err(invalid)?;
            let named = self.ids.owner_label(position.owner).and_then(|label| self.ids.label_origin(label))
                .is_some_and(|origin| matches!(origin,LabelOrigin::Binding(_)))
                || position.path.iter().any(|component| matches!(component,Component::Field(symbol)
                    if self.symbols.symbol(*symbol).is_some_and(|s| matches!(s.kind,crate::symbol::SymbolKind::Variable | crate::symbol::SymbolKind::Parameter))));
            let mut seed = if named {
                when
            } else {
                state.guards.falsehood()
            };
            // Insert before following edges; recursive relationships cannot
            // create an unbounded traversal of the same saved position.
            seeds.insert(position.clone(), seed);
            if named || state.guards.is_false(when).map_err(guard_error)? {
                continue;
            }
            // The interval is held by the result binding. Follow its real
            // predecessor to a named source, never the descriptor allocation.
            let derived = state
                .position(&position)
                .ok_or_else(|| ValidationError::DanglingTarget(position.clone()))?
                .bounds
                .clone()
                .predicate(&mut state.guards, |b| b.derived)
                .map_err(guard_error)?;
            let selected = state.guards.and(derived, when).map_err(guard_error)?;
            if !state.guards.is_false(selected).map_err(guard_error)? {
                for member in state.resource_memberships(&position) {
                    for (edge, target) in member
                        .guarded_values(&mut state.guards, selected)
                        .map_err(guard_error)?
                    {
                        if let Some(target) = target {
                            let previous = dependents
                                .entry(target.clone())
                                .or_default()
                                .entry(position.clone())
                                .or_insert(state.guards.falsehood());
                            *previous = state.guards.or(*previous, edge).map_err(guard_error)?;
                            pending.push(target.clone());
                        }
                    }
                }
            }
            for depth in (0..=position.path.len()).rev() {
                let mut ancestor = position.clone();
                ancestor.path.truncate(depth);
                let regions = state.structural(&ancestor, StructuralField::Region);
                for (under, region) in regions
                    .guarded_values(&mut state.guards, when)
                    .map_err(guard_error)?
                {
                    let StructuralValue::Region(Some(region)) = region else {
                        continue;
                    };
                    let Some(root) = state.stack(region) else {
                        continue;
                    };
                    let present = state
                        .stacks
                        .contains_when(&mut state.guards, root, &ancestor)
                        .map_err(|e| invalid(e.into()))?;
                    let under = state.guards.and(under, present).map_err(guard_error)?;
                    if state.guards.is_false(under).map_err(guard_error)? {
                        continue;
                    }
                    let predecessor = state
                        .stacks
                        .member_predecessor(&mut state.guards, root, &ancestor, under)
                        .map_err(|e| invalid(e.into()))?;
                    for (edge, target) in predecessor
                        .guarded_values(&mut state.guards, under)
                        .map_err(guard_error)?
                    {
                        match target {
                            ConditionalTop::Empty => {}
                            ConditionalTop::Input(_) => {
                                seed = state.guards.or(seed, edge).map_err(guard_error)?;
                            }
                            ConditionalTop::Owner(target) => {
                                let mut target = target.clone();
                                target.path.extend_from_slice(&position.path[depth..]);
                                let previous = dependents
                                    .entry(target.clone())
                                    .or_default()
                                    .entry(position.clone())
                                    .or_insert(state.guards.falsehood());
                                *previous =
                                    state.guards.or(*previous, edge).map_err(guard_error)?;
                                pending.push(target);
                            }
                        }
                    }
                }
            }
            seeds.insert(position, seed);
        }
        // Least fixed point over guarded links. Revisiting a node propagates
        // only newly established origin predicates, preserving cycles/diamonds
        // without walking combinations of complete chains.
        let mut pending: std::collections::VecDeque<_> = seeds
            .iter()
            .filter_map(|(p, g)| (!state.guards.is_false(*g).unwrap()).then_some(p.clone()))
            .collect();
        while let Some(target) = pending.pop_front() {
            let value = seeds[&target];
            for (position, edge) in dependents.get(&target).into_iter().flatten() {
                let candidate = state.guards.and(value, *edge).map_err(guard_error)?;
                let previous = seeds[position];
                let updated = state.guards.or(previous, candidate).map_err(guard_error)?;
                if previous != updated {
                    seeds.insert(position.clone(), updated);
                    pending.push_back(position.clone());
                }
            }
        }
        Ok(seeds[source])
    }
}
