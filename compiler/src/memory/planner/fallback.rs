//! Stable linked storage when an inline destination cannot cover construction
//! and lifetime. Selection uses saved physical trajectories, never AST cases.
use super::*;

/// One entry per reservation during this placement pass. The witness and
/// its birth frames are fixed. Only the set of addresses using it can change.
pub(super) enum Fallback {
    Pending,
    Visiting,
    Done,
    Scoped {
        values: Vec<AddressId>,
        scope: ScopeInstance,
    },
}

impl Fallback {
    pub(super) fn scope_for(&self, members: &[AddressId]) -> Option<ScopeInstance> {
        match self {
            Self::Scoped { values, scope } if values == members => Some(*scope),
            _ => None,
        }
    }
}

impl Pass<'_> {
    pub(super) fn plan_fallbacks(
        &self,
        sites: &[AllocationSite],
        reservations: &mut [Reservation],
        addresses: &mut BTreeMap<AddressId, StoragePlace>,
        baseline: &BTreeMap<AddressId, StoragePlace>,
        placements: &mut Vec<Placement>,
    ) -> Result<Vec<Fallback>, MemoryErrorKind> {
        let mut states: Vec<_> = reservations.iter().map(|_| Fallback::Pending).collect();
        if !self.optimize {
            return Ok(states);
        }
        for id in 0..reservations.len() {
            self.fallback(
                ReservationId(id),
                sites,
                reservations,
                addresses,
                baseline,
                placements,
                &mut states,
            )?;
        }
        Ok(states)
    }

    fn fallback(
        &self,
        id: ReservationId,
        sites: &[AllocationSite],
        reservations: &mut [Reservation],
        addresses: &mut BTreeMap<AddressId, StoragePlace>,
        baseline: &BTreeMap<AddressId, StoragePlace>,
        placements: &mut Vec<Placement>,
        states: &mut [Fallback],
    ) -> Result<(), MemoryErrorKind> {
        match states[id.0] {
            Fallback::Done | Fallback::Scoped { .. } => return Ok(()),
            Fallback::Visiting => {
                return Err(MemoryErrorKind::IncompatiblePlacement(
                    "cyclic linked storage requirement".into(),
                ));
            }
            Fallback::Pending => states[id.0] = Fallback::Visiting,
        }
        let r = reservations[id.0].clone();
        let current = &addresses[&r.witness];
        if current.base != StorageBase::Reservation(id) || r.owner.is_some() {
            states[id.0] = Fallback::Done;
            return Ok(());
        }
        let birth = &self.births[&r.witness];
        let values = self.reservation_values(id, addresses);
        let safe_scope = self
            .common_live_scope(&values, &birth.frames)
            .filter(|scope| r.scope == Some(*scope) || self.can_hoist(scope.scope, birth));
        let persistent = self
            .body
            .state
            .storage
            .suspensions
            .iter()
            .any(|s| self.any_live_at(s.point, &values));
        let stored = self.retained_storage.get(&id).copied();
        if let Some(scope) = safe_scope.filter(|_| !persistent && stored.is_none()) {
            states[id.0] = Fallback::Scoped { values, scope };
            return Ok(());
        }
        let parent = common_parent(r.witness, &self.parents, &self.aliases);
        // A stored sequence item has a cell in separate backing, not a static
        // field of the descriptor. Keep its existing reservation through the
        // common retention proof instead of inventing a descriptor byte offset.
        let sequence_item = parent.is_some_and(|(parent, component)| {
            matches!(component, Component::Index(_) | Component::Element(_))
                && self.info.identities().address(parent).is_some_and(|a| {
                    matches!(
                        self.program.types().get(a.ty),
                        Some(crate::types::Type::Sequence(_))
                    )
                })
        });
        if stored.is_some() || parent.is_none() || sequence_item {
            // A transported interior value can keep its original reservation
            // alive after the old descriptor ends. Its outgoing owner retains
            // the whole physical allocation; no payload is relocated.
            if let Some(holder) =
                stored.or_else(|| self.retention_holder(id, addresses, reservations))
            {
                if sites[r.site.0].repeated
                    && (stored.is_some() || self.reuse_proof(&birth.key).is_none())
                {
                    return Err(MemoryErrorKind::RepeatedEscape(r.witness));
                }
                let mut place = addresses[&holder].clone();
                let anchor = reservation_base(&place, addresses, &mut BTreeSet::new());
                if let Some(owner) = anchor {
                    self.fallback(
                        owner,
                        sites,
                        reservations,
                        addresses,
                        baseline,
                        placements,
                        states,
                    )?;
                    place = addresses[&holder].clone();
                }
                let anchor = reservation_base(&place, addresses, &mut BTreeSet::new());
                if let Some(owner) = anchor
                    && stored.is_some()
                {
                    let enclosing = &mut reservations[owner.0];
                    let parent = &self.births[&enclosing.witness];
                    if parent.step > birth.step {
                        let scope = enclosing
                            .scope
                            .ok_or(MemoryErrorKind::UnresolvedEscape(r.witness))?;
                        if !birth.frames.contains(&scope) || sites[enclosing.site.0].repeated {
                            return Err(MemoryErrorKind::UnresolvedEscape(r.witness));
                        }
                        enclosing.point = ReservationPoint::ScopeEntry(scope.scope);
                    }
                }
                let scope = anchor.and_then(|owner| reservations[owner.0].scope);
                let point = anchor
                    .map(|owner| reservations[owner.0].point.clone())
                    .unwrap_or(ReservationPoint::CallerResult);
                let record = &mut reservations[id.0];
                record.holder = Some(place.clone());
                record.retainer = Some(place);
                record.owner = anchor;
                record.scope = scope;
                record.point = point;
                record.place = StoragePlace {
                    base: if anchor.is_some() {
                        StorageBase::Reservation(id)
                    } else {
                        StorageBase::Attached(id)
                    },
                    offset: 0,
                };
                let after = record.place.clone();
                for mapped in addresses.values_mut() {
                    if mapped.base == StorageBase::Reservation(id) {
                        mapped.base = after.base.clone();
                    }
                }
                placements.push(Placement {
                    address: r.witness,
                    before: baseline[&r.witness].clone(),
                    after,
                    reason: PlacementReason::RetainedReservation { holder },
                });
            }
            states[id.0] = Fallback::Done;
            return Ok(());
        }
        let (parent, component) = parent.unwrap();
        // A repeated site needs an explicit finite reuse proof before it can
        // use one pre-reserved owner slot. No bound follows from syntax alone.
        if sites[r.site.0].repeated && self.reuse_proof(&birth.key).is_none() {
            return Err(MemoryErrorKind::RepeatedEscape(r.witness));
        }
        let Some(parent_place) = addresses.get(&parent).cloned() else {
            states[id.0] = Fallback::Done;
            return Ok(());
        };
        let anchor = reservation_base(&parent_place, addresses, &mut BTreeSet::new());
        if let Some(owner) = anchor {
            if owner == id {
                return Err(MemoryErrorKind::UnresolvedEscape(r.witness));
            }
            self.fallback(
                owner,
                sites,
                reservations,
                addresses,
                baseline,
                placements,
                states,
            )?;
        }
        let parent_place = addresses[&parent].clone();
        let ty = self
            .info
            .identities()
            .address(parent)
            .ok_or_else(|| MemoryErrorKind::MissingEvidence("missing linked holder type".into()))?
            .ty;
        let Some(field) = self.layouts.get(ty).and_then(|l| l.fields.get(&component)) else {
            states[id.0] = Fallback::Done;
            return Ok(());
        };
        if field.ty != birth.key.ty {
            return Err(MemoryErrorKind::IncompatiblePlacement(
                "linked holder type mismatch".into(),
            ));
        }
        let mut holder = parent_place;
        holder.offset = holder
            .offset
            .checked_add(field.offset)
            .ok_or(MemoryErrorKind::Overflow)?;
        let anchor = reservation_base(&holder, addresses, &mut BTreeSet::new());
        let (place, scope, point) = if let Some(owner) = anchor {
            let owner_birth = &self.births[&reservations[owner.0].witness];
            // After its creation, the containing reservation must remain needed
            // everywhere this linked storage is live. Before creation, an early
            // virtual reservation can cover construction, without initialization.
            let values = self.reservation_values(id, addresses);
            let owner_values = self.reservation_values(owner, addresses);
            let owner_boundary = before_point(&self.body.state.steps[owner_birth.step]);
            if self.lifetime_points.iter().any(|&point| {
                point.ordinal() >= owner_boundary.ordinal()
                    && self.any_live_at(point, &values)
                    && !self.any_live_at(point, &owner_values)
            }) {
                return Err(MemoryErrorKind::UnresolvedEscape(r.witness));
            }
            let owner_record = &reservations[owner.0];
            // A local owner that is not yet reserved needs an independent
            // earlier-placement proof. Do not silently schedule its dependency
            // after the child's construction. Foreign construction is covered
            // by the containing caller's pre-invocation result reservation.
            if birth.local && birth.step < owner_birth.step {
                return Err(MemoryErrorKind::UnresolvedEscape(r.witness));
            }
            (
                StoragePlace {
                    base: StorageBase::Reservation(id),
                    offset: 0,
                },
                owner_record.scope,
                owner_record.point.clone(),
            )
        } else {
            (
                StoragePlace {
                    base: StorageBase::Attached(id),
                    offset: 0,
                },
                None,
                ReservationPoint::CallerResult,
            )
        };
        let record = &mut reservations[id.0];
        record.owner = anchor;
        record.holder = Some(holder);
        record.scope = scope;
        record.point = point;
        record.place = place.clone();
        for (&value, mapped) in addresses.iter_mut() {
            if canonical_address(value, &self.aliases) == r.witness {
                *mapped = place.clone();
            } else if mapped.base == StorageBase::Reservation(id) {
                // Inline descendants are views of these same bytes. Forward
                // their offsets when the containing requirement becomes external.
                mapped.base = place.base.clone();
                mapped.offset = place
                    .offset
                    .checked_add(mapped.offset)
                    .ok_or(MemoryErrorKind::Overflow)?;
            }
        }
        placements.push(Placement {
            address: r.witness,
            before: baseline[&r.witness].clone(),
            after: place,
            reason: PlacementReason::LinkedComponent { parent, component },
        });
        states[id.0] = Fallback::Done;
        Ok(())
    }
    /// Find a stored descendant transported into a different owner. Its source
    /// allocation stays intact and follows that owner's reservation lifetime.
    fn retention_holder(
        &self,
        id: ReservationId,
        addresses: &BTreeMap<AddressId, StoragePlace>,
        reservations: &[Reservation],
    ) -> Option<AddressId> {
        let values = self.reservation_values(id, addresses);
        let uses = |address: &AddressId| values.contains(address);
        let candidates: BTreeSet<_> = self
            .parents
            .iter()
            .filter(|(child, _)| uses(child))
            .flat_map(|(_, parents)| parents.iter().map(|(parent, _)| *parent))
            .filter(|parent| !uses(parent))
            .collect();
        // A live allocation can reach different components on mutually
        // exclusive exits. Prove the actual edge on each exit. Only the
        // caller's result at offset zero must be common to all of them.
        let storage = &self.body.state.storage;
        let mut holder = None;
        let retained_by_result = storage.exits.iter().all(|exit| {
            if !self.any_live_at(exit.point, &values) {
                return true;
            }
            let Some(root) = exit.value else { return false };
            if !addresses
                .get(&root)
                .is_some_and(|p| p.base == StorageBase::Result && p.offset == 0)
            {
                return false;
            }
            let retained = exit.nodes.iter().filter(|child| uses(child)).any(|child| {
                candidates.iter().any(|parent| {
                    exit.nodes.contains(parent)
                        && addresses
                            .get(parent)
                            .is_some_and(|p| p.base == StorageBase::Result)
                        && storage.has_parent(*child, *parent, exit.point)
                })
            });
            holder = Some(root);
            retained
        });
        if retained_by_result && holder.is_some() {
            return holder;
        }
        for parent in candidates {
            let Some(place) = addresses.get(&parent) else {
                continue;
            };
            // Supplied inputs and persistent frames already have external
            // storage. Retain the same finite dependency when the saved holder
            // remains present throughout every live use of the dependent.
            if matches!(place.base, StorageBase::Input(_) | StorageBase::StateFrame)
                && self
                    .lifetime_points
                    .iter()
                    .all(|&point| !self.any_live_at(point, &values) || self.live_at(parent, point))
            {
                return Some(parent);
            }
            let Some(owner) = reservation_base(place, addresses, &mut BTreeSet::new()) else {
                continue;
            };
            let witness = reservations[owner.0].witness;
            let Some(birth) = self.births.get(&witness) else {
                continue;
            };
            if self.births[&reservations[id.0].witness].local
                && self.births[&reservations[id.0].witness].step < birth.step
            {
                continue;
            }
            let owner_values = self.reservation_values(owner, addresses);
            let birth_boundary = before_point(&self.body.state.steps[birth.step]);
            if self
                .lifetime_points
                .iter()
                .all(|&point| {
                    point.ordinal() < birth_boundary.ordinal()
                        || !self.any_live_at(point, &values)
                        || self.any_live_at(point, &owner_values)
                })
            {
                return Some(parent);
            }
        }
        None
    }
}
