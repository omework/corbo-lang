//! Publish append placement witnesses from saved primitive transitions. Physical
//! lifetimes use the common reservation/retention proof, not another validator.
use super::*;

impl Pass<'_> {
    pub(super) fn plan_insertions(
        &self,
        addresses: &BTreeMap<AddressId, StoragePlace>,
        locations: &[MemoryLocation],
    ) -> Result<Vec<SequenceInsertion>, MemoryErrorKind> {
        let gap = |message: &str| MemoryErrorKind::MissingEvidence(message.into());
        let mut result = vec![];
        for (row, location) in self.body.state.steps.iter().zip(locations) {
            let Some(loc) = row.operation.as_ref() else {
                continue;
            };
            let FlowInstruction::AppendSequence { .. } = &loc.instruction else {
                continue;
            };
            let insertions = row
                .insertions
                .as_ref()
                .ok_or_else(|| gap("append has no saved insertion resource"))?
                .as_ref()
                .map_err(|why| gap(why))?;
            state::source_point(self.info.effects(), &row.source, loc.node, &loc.instruction)?;
            for saved_insertion in insertions {
                let inserted = &saved_insertion.value;
                let ty = self
                    .info
                    .identities()
                    .address(inserted.sequence)
                    .ok_or_else(|| gap("append has no saved sequence type"))?
                    .ty;
                let Some(crate::types::Type::Sequence(element)) = self.program.types().get(ty)
                else {
                    return Err(gap("append position is not sequence storage"));
                };
                let copy = inserted.copy;
                if !copy && inserted.item != inserted.source {
                    return Err(gap("append changed the retained storage identity"));
                }
                let local = row.calls.is_empty() && row.source.body == self.body.effects.key;
                // A scalar copy's old source can belong solely to the callee's
                // workspace. Its copy/access witness is still saved here, while
                // that body's own plan proves its source binding. The destination
                // and sequence must remain represented in this plan in all cases.
                let required = std::iter::once(inserted.sequence)
                    .chain(std::iter::once(inserted.item))
                    .chain((local || !copy).then_some(inserted.source));
                for address in required {
                    if addresses
                        .get(&address)
                        .is_none_or(|p| p.base == StorageBase::Vacant)
                    {
                        return Err(gap(&format!(
                            "append has no stable physical storage binding for {address:?} (sequence {:?}, item {:?}, source {:?})",
                            inserted.sequence, inserted.item, inserted.source
                        )));
                    }
                }
                let saved = self
                    .layouts
                    .sequence_cell(*element)
                    .ok_or(MemoryErrorKind::MissingLayout(*element))?;
                let cell = saved.cell;
                let field = saved.field.clone();
                if field.is_none() != copy {
                    return Err(gap("element layout disagrees with scalar copy evidence"));
                }
                result.push(SequenceInsertion {
                    condition: saved_insertion.condition.clone(),
                    location: location.clone(),
                    node: loc.node,
                    sequence: inserted.sequence,
                    source: inserted.source,
                    item: inserted.item,
                    copy,
                    component: inserted.component,
                    cell,
                    field,
                });
            }
        }
        Ok(result)
    }
}

/// Follow existing physical projections to their allocation, including a
/// sequence field of an input. An element index is never a descriptor offset.
fn root(
    places: &BTreeMap<AddressId, StoragePlace>,
    mut id: AddressId,
) -> Result<(AddressId, &StorageBase), MemoryErrorKind> {
    for _ in 0..=places.len() {
        let place = places
            .get(&id)
            .ok_or(MemoryErrorKind::UnresolvedEscape(id))?;
        match &place.base {
            StorageBase::Projection(parent, _) => id = *parent,
            base => return Ok((id, base)),
        }
    }
    Err(MemoryErrorKind::UnresolvedEscape(id))
}

impl Pass<'_> {
    /// An input installed inside a prepared item keeps its own storage.
    /// Translate the callee's input indices at each actual call. Unioning
    /// possible retention here only prolongs reservations, never ownership.
    pub(super) fn link_inserted_inputs(
        &mut self,
        places: &BTreeMap<AddressId, StoragePlace>,
        insertions: &[SequenceInsertion],
        callees: &HashMap<BodyKey, BodyMemoryPlan>,
    ) -> Result<BTreeSet<(usize, usize)>, MemoryErrorKind> {
        let mut edges = BTreeSet::new();
        if insertions.iter().any(|i| !i.copy) {
            let mut children = BTreeMap::<_, Vec<_>>::new();
            for (child, parent, _) in self.lifetimes.storage.parent_relations() {
                children.entry(parent).or_default().push(child);
            }
            for item in insertions
                .iter()
                .filter(|i| !i.copy && i.location.calls.is_empty())
            {
                let mut todo = vec![item.item];
                let mut seen = BTreeSet::new();
                while let Some(id) = todo.pop() {
                    if !seen.insert(id) {
                        continue;
                    }
                    if let Some(StorageBase::Input(i)) = places.get(&id).map(|p| &p.base)
                        && self.body.effects.parameters[*i].contract.retain
                    {
                        edges.insert((id, item.sequence));
                    }
                    if let Some(next) = children.get(&id) {
                        todo.extend(next);
                    }
                }
            }
        }
        for &index in &self.invocations {
            let step = &self.body.state.steps[index];
            if !step.calls.is_empty() || step.source.body != self.body.effects.key {
                continue;
            }
            let Some(LocatedInstruction {
                instruction: FlowInstruction::Invoke { callee, .. },
                ..
            }) = &step.operation
            else {
                continue;
            };
            let Some(plan) = callees.get(callee) else {
                continue;
            };
            let Some(Ok(call)) = &step.invocation else {
                continue;
            };
            for &(source, owner) in &plan.stored_inputs {
                for input in &call.inputs[source] {
                    for holder in &call.inputs[owner] {
                        edges.insert((input.value, holder.value));
                    }
                }
            }
        }
        let mut forwarded = BTreeSet::new();
        for (input, owner) in edges {
            let (source, base) = root(places, input)?;
            let (holder, target) = root(places, owner)?;
            if base == target {
                continue;
            }
            match (base, target) {
                (StorageBase::Input(i), StorageBase::Input(j)) => {
                    forwarded.insert((*i, *j));
                }
                (StorageBase::Reservation(id), _) => {
                    if !self.optimize {
                        return Err(MemoryErrorKind::UnresolvedEscape(source));
                    }
                    if self
                        .retained_storage
                        .insert(*id, holder)
                        .is_some_and(|other| places[&other] != places[&holder])
                    {
                        return Err(MemoryErrorKind::UnresolvedEscape(source));
                    }
                }
                _ => {}
            }
        }
        Ok(forwarded)
    }
}
