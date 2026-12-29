//! Resolve only the inputs requested by cleanup and binding edits. No ownership tree/checkpoint query
//! or enumeration of saved ownership cases belongs to executable lowering.
use super::*;
use crate::ownership::{MetadataMode, MetadataSelection};
impl Lowerer<'_> {
    fn stores_metadata(&self, target: &Place) -> bool {
        let Some(field) = target.fields.last() else {
            return true;
        };
        if field.sequence.as_ref().is_some_and(|s| s.raw) {
            return false;
        }
        // A mutable call may change which variant is active. A leaf without
        // finalization has no cleanup choice to transport across that call.
        let effects = self.program.ownership().unwrap().effects();
        !matches!(
            self.program.types().get(field.ty),
            Some(Type::Builtin(_) | Type::Unit)
        ) || effects.cleanup(field.ty).is_some()
    }
    pub(super) fn metadata_mode(&self, mode: &MetadataMode) -> Result<Disposition, Error> {
        match mode {
            MetadataMode::Definitive(value) => Ok(Disposition::Definitive(*value)),
            MetadataMode::Input(input) => {
                let mut inputs = self.cleanup_inputs.borrow_mut();
                let index = inputs
                    .iter()
                    .position(|saved| saved == input)
                    .unwrap_or_else(|| {
                        inputs.push(input.clone());
                        inputs.len() - 1
                    });
                Ok(Disposition::Input(index))
            }
            MetadataMode::Produced(_) => {
                Err(self.gap("a produced disposition requires its saved binding witness"))
            }
        }
    }
    pub(super) fn entry_metadata(
        &self,
        types: &BTreeMap<SlotId, TypeId>,
    ) -> Result<Vec<Instruction>, Error> {
        let info = self.program.ownership().unwrap();
        let mut values = vec![];
        for value in &self.body.proof.entry.metadata {
            if !types.contains_key(&value.place.slot) {
                continue;
            }
            let Ok((target, guards)) = self.guarded_place(&value.place, types) else {
                continue;
            };
            if !self.stores_metadata(&target) {
                continue;
            }
            let mode =
                self.body
                    .proof
                    .entry
                    .metadata_mode(value, info.identities(), info.effects());
            // The caller specializes this entry on its input recipes.
            // An unchanged input needs no additional edit.
            if !matches!(mode, MetadataMode::Input(_)) {
                values.push((target, guards, self.metadata_mode(&mode)?));
            }
        }
        Ok(if values.is_empty() {
            vec![]
        } else {
            vec![Instruction::Evidence { values }]
        })
    }
    pub(super) fn evidence(
        &self,
        point: (BlockId, Option<usize>),
        types: &BTreeMap<SlotId, TypeId>,
    ) -> Result<Vec<Instruction>, Error> {
        let mut values = vec![];
        for resource in self.body.proof.metadata.get(&point).into_iter().flatten() {
            if !types.contains_key(&resource.target.slot) {
                continue;
            }
            let Ok((target, guards)) = self.guarded_place(&resource.target, types) else {
                continue;
            };
            if !self.stores_metadata(&target) {
                continue;
            }
            let mode = match &resource.selection {
                MetadataSelection::Known(mode) => self.metadata_mode(mode)?,
                MetadataSelection::Witness {
                    candidates,
                    transported,
                } => {
                    let witness = candidates.iter().find(|p| types.contains_key(&p.slot));
                    let Some(witness) = witness else {
                        if *transported {
                            continue;
                        }
                        return Err(self.gap(format!(
                            "path-dependent disposition for {:?} at {:?} lacks a saved binding witness",
                            resource.target, point
                        )));
                    };
                    self.binding_disposition(witness, &[], types)?
                }
            };
            values.push((target, guards, mode));
        }
        Ok(if values.is_empty() {
            vec![]
        } else {
            vec![Instruction::Evidence { values }]
        })
    }
}
