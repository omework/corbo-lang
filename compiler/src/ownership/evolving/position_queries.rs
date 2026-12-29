//! The same read equations serve the working state and saved field deltas.
use super::*;
pub(crate) trait IntrinsicRead {
    fn is_read(&self, ty: TypeId) -> bool;
}
impl IntrinsicRead for crate::types::TypeTable {
    fn is_read(&self, ty: TypeId) -> bool {
        self.is_read(ty)
    }
}
impl IntrinsicRead for HashSet<TypeId> {
    fn is_read(&self, ty: TypeId) -> bool {
        self.contains(&ty)
    }
}
macro_rules! position_queries {
    ($state:ty, $ids:ty, $types:ty) => {
        impl $state {
            pub fn structural_flag(
                &mut self,
                position: &OwnershipPosition,
                field: StructuralField,
            ) -> Result<GuardId, EvolvingError> {
                Ok(self
                    .structural(position, field)
                    .predicate(&mut self.guards, |value| {
                        *value == StructuralValue::Flag(true)
                    })?)
            }
            pub(super) fn relevant_child_when(
                &mut self,
                position: &OwnershipPosition,
                component: Component,
            ) -> Result<GuardId, EvolvingError> {
                let present = self.structural_flag(position, StructuralField::Child(component))?;
                if let Component::Alternative(tag, _) = component {
                    let possible =
                        self.structural_flag(position, StructuralField::Alternative(tag))?;
                    Ok(self.guards.and(present, possible)?)
                } else {
                    Ok(present)
                }
            }
            /// Schema/lifetime presence, independent of active access. A cached child
            /// field does not survive deletion or consumption of an ancestor binding.
            pub(super) fn position_present_when(
                &mut self,
                position: &OwnershipPosition,
            ) -> Result<GuardId, EvolvingError> {
                let mut present = self.owner_live_when(position.owner)?;
                if self.guards.is_false(present)? {
                    return Ok(present);
                }
                for depth in 0..=position.path.len() {
                    let mut ancestor = position.clone();
                    ancestor.path.truncate(depth);
                    let Some(facts) = self.position(&ancestor).cloned() else {
                        return Ok(self.guards.falsehood());
                    };
                    let exists = facts
                        .initialization
                        .predicate(&mut self.guards, |i| *i != Initialization::Ended)?;
                    present = self.guards.and(present, exists)?;
                    if self.guards.is_false(present)? {
                        return Ok(present);
                    }
                    if let Some(&component) = position.path.get(depth) {
                        let child = self.relevant_child_when(&ancestor, component)?;
                        present = self.guards.and(present, child)?;
                        if self.guards.is_false(present)? {
                            return Ok(present);
                        }
                    }
                }
                Ok(present)
            }
            /// The top identifies storage even while a peer keeps it masked.
            /// It never authorizes use. Access also requires all masks to end.
            pub(super) fn position_top_when(
                &mut self,
                position: &OwnershipPosition,
            ) -> Result<GuardId, EvolvingError> {
                let regions = self.structural(position, StructuralField::Region);
                let all = self.guards.truth();
                let mut active = self.guards.falsehood();
                for (under, value) in regions.guarded_values(&mut self.guards, all)? {
                    if let StructuralValue::Region(Some(region)) = value {
                        if let Some(root) = self.stack(region) {
                            let selected =
                                self.stacks.active_when(&mut self.guards, root, position)?;
                            let selected = self.guards.and(under, selected)?;
                            active = self.guards.or(active, selected)?;
                        }
                    }
                }
                Ok(active)
            }

            pub fn position_active_when(
                &mut self,
                position: &OwnershipPosition,
            ) -> Result<GuardId, EvolvingError> {
                let mut active = self.position_top_when(position)?;
                for id in self.mask_members(position) {
                    let held = self.structural_flag(position, StructuralField::MaskMember(id))?;
                    let free = self.guards.not(held)?;
                    active = self.guards.and(active, free)?;
                }
                Ok(active)
            }

            /// A shadow is covered only when this very aggregate also contains
            /// the active acquisition above it. Selecting the shadow as the
            /// operand itself must still fail. Membership and stack selection
            /// must hold on the same path.
            pub(super) fn held_inside_when(
                &mut self,
                container: &OwnershipPosition,
                shadow: &OwnershipPosition,
                when: GuardId,
            ) -> Result<GuardId, EvolvingError> {
                let mut covered = self.guards.falsehood();
                let regions = self.structural(shadow, StructuralField::Region);
                for (under, region) in regions.guarded_values(&mut self.guards, when)? {
                    let StructuralValue::Region(Some(region)) = region else { continue };
                    let Some(stack) = self.stack(region) else { continue };
                    let tops = self.stacks.top(&mut self.guards, stack)?;
                    for (live, top) in tops.guarded_values(&mut self.guards, under)? {
                        let ConditionalTop::Owner(member) = top else { continue };
                        if member == shadow
                            || member.owner != container.owner
                            || !member.path.is_empty()
                        {
                            continue;
                        }
                        let previous = self.stacks.predecessor(
                            &mut self.guards, stack, member, live,
                        )?;
                        let owes = previous.predicate(&mut self.guards, |v| {
                            matches!(v, ConditionalTop::Owner(p) if p == shadow)
                        })?;
                        let active = self.guards.and(live, owes)?;
                        if self.guards.is_false(active)? { continue; }
                        let mut pending = vec![(container.clone(), active)];
                        while let Some((position, guard)) = pending.pop() {
                            let held = self
                                .structural(&position, StructuralField::Resource(region.clone()))
                                .predicate(&mut self.guards, |v| {
                                    matches!(v, StructuralValue::Resource(Some(p)) if p == member)
                                })?;
                            let hit = self.guards.and(guard, held)?;
                            covered = self.guards.or(covered, hit)?;
                            if self.guards.implies(active, covered)? {
                                break;
                            }
                            for field in self.child_fields(&position) {
                                let present = self.relevant_child_when(&position, field)?;
                                let live = self.guards.and(guard, present)?;
                                if !self.guards.is_false(live)? {
                                    let mut child = position.clone();
                                    child.path.push(field);
                                    pending.push((child, live));
                                }
                            }
                        }
                    }
                }
                Ok(covered)
            }

            /// Descendant ownership is checked per field. Independent G/H masks never
            /// create four complete object trees, even when both fields are queried.
            pub fn position_available_when(
                &mut self,
                position: &OwnershipPosition,
                ids: &$ids,
            ) -> Result<GuardId, EvolvingError> {
                self.position_condition_when(position, ids, true)
            }
            fn position_condition_when(
                &mut self,
                position: &OwnershipPosition,
                ids: &$ids,
                require_initialized: bool,
            ) -> Result<GuardId, EvolvingError> {
                fn visit(
                    state: &mut $state,
                    p: &OwnershipPosition,
                    container: &OwnershipPosition,
                    memo: &mut HashMap<OwnershipPosition, GuardId>,
                    ids: &$ids,
                    require_initialized: bool,
                ) -> Result<GuardId, EvolvingError> {
                    if let Some(&known) = memo.get(p) {
                        return Ok(known);
                    }
                    let Some(facts) = state.position(p).cloned() else {
                        return Ok(state.guards.falsehood());
                    };
                    let mut available = state.position_active_when(p)?;
                    if require_initialized {
                        let initialized =
                            facts.initialization.predicate(&mut state.guards, |value| {
                                *value == Initialization::Initialized
                            })?;
                        let phase = state.guards.not(facts.initializing)?;
                        available = state.guards.and(available, initialized)?;
                        available = state.guards.and(available, phase)?;
                    }
                    for component in state.child_fields(p) {
                        if crate::ownership::regions::component_is_empty(ids, component) {
                            continue;
                        }
                        let mut present =
                            state.structural_flag(p, StructuralField::Child(component))?;
                        if let Component::Alternative(tag, _) = component {
                            let possible =
                                state.structural_flag(p, StructuralField::Alternative(tag))?;
                            present = state.guards.and(present, possible)?;
                        }
                        let mut child = p.clone();
                        child.path.push(component);
                        let mut child_available =
                            visit(state, &child, container, memo, ids, require_initialized)?;
                        if !state.guards.implies(present, child_available)? {
                            let internal = state.held_inside_when(container, &child, present)?;
                            child_available = state.guards.or(child_available, internal)?;
                        }
                        let absent = state.guards.not(present)?;
                        let permitted = state.guards.or(absent, child_available)?;
                        available = state.guards.and(available, permitted)?;
                    }
                    // A carrier cannot be moved/finalized while a contained
                    // resource has a live descendant acquisition. Membership
                    // guards use the same domain as the selected stack tops;
                    // absence on another branch imposes no requirement there.
                    for membership in state.resource_memberships(p) {
                        let all = state.guards.truth();
                        for (under, member) in membership.guarded_values(&mut state.guards, all)? {
                            let Some(member) = member else { continue; };
                            let member_available =
                                visit(state, member, member, memo, ids, require_initialized)?;
                            let absent = state.guards.not(under)?;
                            let permitted = state.guards.or(absent, member_available)?;
                            available = state.guards.and(available, permitted)?;
                        }
                    }
                    memo.insert(p.clone(), available);
                    Ok(available)
                }
                visit(
                    self,
                    position,
                    position,
                    &mut HashMap::new(),
                    ids,
                    require_initialized,
                )
            }
            pub fn position_read_when(
                &mut self,
                position: &OwnershipPosition,
                ids: &$ids,
                types: &$types,
            ) -> Result<GuardId, EvolvingError> {
                let mut read = self.guards.falsehood();
                for depth in 0..=position.path.len() {
                    let mut ancestor = position.clone();
                    ancestor.path.truncate(depth);
                    let Some(facts) = self.position(&ancestor).cloned() else {
                        continue;
                    };
                    read = self.guards.or(read, facts.read)?;
                    let storage = self.structural(&ancestor, StructuralField::Storage);
                    let intrinsic = storage.predicate(&mut self.guards, |value| match value {
                        StructuralValue::Storage(Some(address)) => {
                            ids.address(*address).is_some_and(|a| types.is_read(a.ty))
                        }
                        _ => false,
                    })?;
                    let complete = self.guards.not(facts.initializing)?;
                    let intrinsic = self.guards.and(intrinsic, complete)?;
                    read = self.guards.or(read, intrinsic)?;
                }
                Ok(read)
            }
        }
    };
}
pub(super) use position_queries;
