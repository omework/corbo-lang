//! Completion of the AST's unresolved RHS type input. This is called by typed
//! lowering once, with its saved concrete type and evaluated source occurrence.
//! The result contains direct updates, not a scalar test or assignment opcode.
use super::*;
use crate::{ast::NodeId, types::TypeId};
use std::collections::BTreeMap;

pub(super) type BodyRhsMutations = BTreeMap<(BlockId, usize), PreparedRhsMutation>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedRhsMutation {
    pub source: NodeId,
    pub receiver: NodeId,
    pub ty: TypeId,
    pub mutation: OwnershipScopeMutation,
    /// A fresh discriminant to construct at the existing destination address.
    /// Named enum values still transfer by binding, never by scalar copy.
    pub(crate) inline_variant: Option<crate::symbol::SymbolId>,
    /// Set only together with a matching call-site proof obligation.
    pub(super) projected_result: Option<Component>,
}

impl PreparedRhsMutation {
    pub(super) fn complete(
        request: Option<&OwnershipScopeMutation>,
        source: NodeId,
        receiver: NodeId,
        ty: TypeId,
        scalar: bool,
        effect: AssignmentEffect,
    ) -> Result<Self, ValidationError> {
        use OwnershipScopeMutation as M;
        let (source, receiver) = if let Some(M::Unresolved(pending)) = request {
            if pending.node_id.is_none() {
                return Err(super::lowering::gap("RHS mutation request is not indexed"));
            }
            if let Some(input) = &pending.rhs {
                if input.source != source || input.receiver != receiver {
                    return Err(super::lowering::gap(
                        "saved RHS operands differ from the AST mutation request",
                    ));
                }
                (input.source, input.receiver)
            } else {
                return Err(super::lowering::gap(
                    "RHS mutation request lacks structured operand bindings",
                ));
            }
        } else {
            (source, receiver)
        };
        if source == receiver {
            return Err(super::lowering::gap(
                "RHS source and receiving evaluation roles coincide",
            ));
        }
        let mutation = match effect {
            AssignmentEffect::Temporary => M::PushOwner {
                value_node_id: source,
                restitution_binding_node_id: source,
                owner_binding_node_id: receiver,
                read: false,
            },
            AssignmentEffect::Definitive if scalar => M::CreateValueFrom {
                value_node_id: receiver,
                owner_binding_node_id: receiver,
                source_value_node_id: source,
            },
            AssignmentEffect::Definitive => M::ReplaceDefinitiveTopOwner {
                value_node_id: source,
                expected_binding_node_id: source,
                replacement_binding_node_id: receiver,
            },
            AssignmentEffect::Produced => M::ReplaceTopOwner {
                value_node_id: source,
                expected_binding_node_id: source,
                replacement_binding_node_id: receiver,
            },
        };
        Ok(Self {
            source,
            receiver,
            ty,
            mutation,
            inline_variant: None,
            projected_result: None,
        })
    }
}

#[cfg(test)]
mod tests;
