//! Executable finalization equations from the saved shared contracts and ABI.
use super::*;
use crate::{
    Program,
    ownership::Component,
    types::{Type, TypeId},
};
use std::collections::BTreeSet;
pub(super) fn build(
    p: &Program,
    keys: &std::collections::HashMap<BodyKey, usize>,
    functions: &[Function],
    types: &BTreeSet<TypeId>,
) -> Result<Vec<Finalizer>, String> {
    let memory = p.memory().unwrap();
    let effects = p.ownership().unwrap().effects();
    let cell = |field: &crate::memory::FieldLayout| -> Result<ComponentLayout, String> {
        Ok(ComponentLayout {
            sequence: None,
            ty: field.ty,
            offset: field.offset,
            inline: field.inline_layout.is_some(),
            layout: memory
                .layouts
                .get(field.ty)
                .ok_or("missing child finalizer layout")?
                .layout,
        })
    };
    let mut result = vec![];
    for &ty in types {
        let contract = effects
            .finalizer(ty)
            .ok_or_else(|| format!("missing saved finalization contract {ty:?}"))?;
        let layout = memory
            .layouts
            .get(ty)
            .ok_or("missing finalization layout")?;
        let cleanup = if let Some(key) = &contract.cleanup {
            let index = keys
                .get(key)
                .copied()
                .ok_or("missing finalization cleanup entry")?;
            let function = &functions[index];
            let plan = memory.body(key).unwrap();
            let mut attachments = vec![];
            for (id, &required) in function.requirements.iter().enumerate() {
                let r = &plan.reservations[required];
                let size = match &r.size {
                    crate::memory::AddressSize::Known(n) => CallbackSize::Fixed(*n),
                    crate::memory::AddressSize::Capacity(crate::memory::RegionCapacity::Fixed(
                        setting,
                    )) => CallbackSize::Fixed(setting.bytes),
                    crate::memory::AddressSize::Capacity(
                        crate::memory::RegionCapacity::Inherited { fallback },
                    ) => CallbackSize::CallerCapacity {
                        fallback: fallback.map(|s| s.bytes),
                    },
                };
                attachments.push(CallbackResource {
                    id,
                    size,
                    alignment: r.alignment,
                    tail: r.forbidden_tail,
                });
            }
            Some(FinalizerCleanup {
                function: index,
                attachments,
            })
        } else {
            None
        };
        let mut fields = vec![];
        // Fixed arrays finalize their physical inline cells in reverse order.
        // The ownership contract records the shared element type just once.
        let fixed = matches!(p.types().get(ty), Some(Type::Array(..)));
        if fixed {
            for field in layout.fields.values().rev() {
                fields.push((cell(field)?, None));
            }
        }
        let declared;
        let order = if let Some(order) = effects.field_order.get(&ty) {
            order
        } else {
            declared = contract.children.keys().copied().collect::<Vec<_>>();
            &declared
        };
        for component in order.iter().rev() {
            let field = cell(
                layout
                    .fields
                    .get(component)
                    .ok_or("missing finalizer component")?,
            )?;
            let guard = if let Component::Alternative(tag, _) = component {
                let enumeration = layout
                    .enumeration
                    .as_ref()
                    .ok_or("missing finalizer discriminant")?;
                Some(Discriminant {
                    offset: enumeration.tag_offset,
                    value: enumeration.variants[tag],
                })
            } else {
                None
            };
            fields.push((field, guard));
        }
        let sequence = if let Some(element) = contract.element.filter(|_| !fixed) {
            let saved = memory
                .layouts
                .sequence_cell(element)
                .ok_or("missing saved sequence-cell ABI")?;
            let storage = saved.cell;
            let element_cell = saved.field.as_ref().map(cell).transpose()?;
            Some(SequenceFinalizer {
                element,
                stride: storage.size,
                alignment: storage.align,
                cell: element_cell,
            })
        } else {
            None
        };
        result.push(Finalizer {
            id: ty.index(),
            children: vec![],
            deferred: matches!(p.types().get(ty), Some(Type::Future(_))),
            ty,
            cleanup,
            fields,
            sequence,
        });
    }
    // A recursive cycle of fields with no cleanup work has no effect.
    // Compute the least fixed point so a sequence can still reach a clean
    // method through a recursive element type.
    let mut live: BTreeSet<_> = result
        .iter()
        .filter(|f| f.deferred || f.cleanup.is_some())
        .map(|f| f.ty)
        .collect();
    loop {
        let start = live.len();
        for f in &result {
            if f.fields.iter().any(|(field, _)| live.contains(&field.ty))
                || f.sequence
                    .as_ref()
                    .is_some_and(|s| live.contains(&s.element))
            {
                live.insert(f.ty);
            }
        }
        if live.len() == start {
            break;
        }
    }
    result.retain(|f| live.contains(&f.ty));
    for f in &mut result {
        f.fields.retain(|(field, _)| live.contains(&field.ty));
        f.children = f.fields.iter().map(|(child, _)| child.ty.index()).collect();
        if f.sequence
            .as_ref()
            .is_some_and(|s| !live.contains(&s.element))
        {
            f.sequence = None;
        }
    }
    Ok(result)
}
