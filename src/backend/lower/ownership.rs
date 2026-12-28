//! Parametric finalization evidence for incoming value trees. This transports
//! saved possession facts; it performs no ownership transitions or validation.
use super::*;
use crate::ownership::Component;

impl Lowerer<'_> {
    pub(super) fn runtime_disposition(
        &self,
        source: &crate::ownership::Place,
        path: &[Component],
        types: &BTreeMap<SlotId, TypeId>,
    ) -> Result<Disposition, Error> {
        let mut current = source.clone();
        for component in path {
            current = current.component(*component);
        }
        let (source, guards) = self.guarded_place(&current, types)?;
        Ok(Disposition::Value { source, guards })
    }

    pub(super) fn runtime_cleanup_disposition(
        &self,
        source: &crate::ownership::Place,
        replacement: Option<&crate::ownership::Place>,
        types: &BTreeMap<SlotId, TypeId>,
    ) -> Result<Disposition, Error> {
        // A temporary holder may replace an owned component. Only the
        // retiring value and its descendants govern that destruction.
        // Keep the full path for tag guards and for unrelated callbacks.
        let mut current = replacement
            .filter(|root| root.slot == source.slot && source.path.starts_with(&root.path))
            .cloned()
            .unwrap_or_else(|| crate::ownership::Place::whole(source.slot));
        let mut values = vec![self.runtime_disposition(&current, &[], types)?];
        for projection in &source.path[current.path.len()..] {
            current.path.push(projection.clone());
            values.push(self.runtime_disposition(&current, &[], types)?);
        }
        Ok(Disposition::All(values))
    }
}
