//! Saved primitive interface on semantic sequence storage, independent of std
//! container names. Subsequent stages consume this record, not a name lookup.
use super::{
    inference::{InputKind, Session},
    *,
};
use crate::{
    ast::{self, Identified, NodeId},
    member_resolver::MemberErrorKind,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequencePushMember {
    pub receiver: NodeId,
    pub owner: TypeId,
    pub element: TypeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceQueryKind {
    Length,
    Capacity,
    /// Finalize one self-contained element and report the resulting length.
    DropLast(TypeId),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceQueryMember {
    pub receiver: NodeId,
    pub owner: TypeId,
    pub kind: SequenceQueryKind,
}

pub(crate) fn select(
    s: &mut Session<'_>,
    output: &mut MemberTable,
    field: &ast::FieldAccessExpression,
    owner: TypeId,
) -> Result<bool, MemberErrorKind> {
    if field.field.text == "iter"
        && let Some(Type::Sequence(item) | Type::Array(item, _)) = s.types.get(owner)
    {
        let node = field.node_id().unwrap();
        if output.array_iters.contains_key(&node) {
            return Ok(true);
        }
        let item = *item;
        let call = s
            .program
            .parent(node)
            .and_then(|n| s.program.node(n))
            .and_then(|n| n.as_any().downcast_ref::<ast::CallExpression>());
        if !field.type_arguments.is_empty()
            || !call.is_some_and(|c| c.callee.node_id() == Some(node) && c.arguments.is_empty())
        {
            return Err(MemberErrorKind::TypeData(
                "array iter() takes no arguments".into(),
            ));
        }
        let factory = array_factory(s, node, owner, item)?;
        let prototype = s
            .types
            .intern(Type::Callable(CallableType {
                declaration: node,
                parameters: vec![],
                partial_parameters: vec![],
                contracts: vec![],
                return_type: factory.return_type,
                generic_parameters: vec![],
                arguments: vec![],
                is_async: false,
                return_contract: None,
            }))
            .unwrap();
        let known = s.graph.known(prototype);
        s.unify(known, s.inputs[&node].slot, node);
        s.inputs.get_mut(&node).unwrap().kind =
            InputKind::Linked(vec![field.receiver.node_id().unwrap()]);
        output.array_iters.insert(node, factory);
        output.deferred.remove(&node);
        return Ok(true);
    }
    if matches!(s.types.get(owner), Some(Type::Array(..)))
        && matches!(field.field.text.as_str(), "len" | "capacity")
    {
        return select_query(s, output, field, owner);
    }
    let Some(Type::Sequence(element)) = s.types.get(owner) else {
        return Ok(false);
    };
    if matches!(
        field.field.text.as_str(),
        "len" | "capacity" | "drop_last"
    ) {
        return select_query(s, output, field, owner);
    }
    if field.field.text != "push" {
        return Ok(false);
    }
    let element = *element;
    let node = field.node_id().unwrap();
    if output.sequence_pushes.contains_key(&node) {
        return Ok(true);
    }
    if !field.type_arguments.is_empty() {
        return Err(MemberErrorKind::FieldTypeArguments);
    }
    let call = s
        .program
        .parent(node)
        .and_then(|n| s.program.node(n))
        .and_then(|n| n.as_any().downcast_ref::<ast::CallExpression>())
        .filter(|c| c.callee.node_id() == Some(node));
    let Some(call) = call else {
        return Err(MemberErrorKind::TypeData(
            "sequence push must be invoked directly".into(),
        ));
    };
    if call.arguments.len() != 1 {
        return Err(MemberErrorKind::TypeData(
            "sequence push expects one item".into(),
        ));
    }
    let receiver = field.receiver.node_id().unwrap();
    let unit = s.types.intern(Type::Unit).unwrap();
    let prototype = s
        .types
        .intern(Type::Callable(CallableType {
            declaration: node,
            parameters: vec![element],
            partial_parameters: vec![],
            contracts: vec![ParameterContract {
                retain: true,
                read: false,
                send: false,
            }],
            return_type: unit,
            generic_parameters: vec![],
            arguments: vec![],
            is_async: false,
            return_contract: None,
        }))
        .unwrap();
    let known = s.graph.known(prototype);
    s.unify(known, s.inputs[&node].slot, node);
    s.inputs.get_mut(&node).unwrap().kind = InputKind::Linked(vec![receiver]);
    output.sequence_pushes.insert(
        node,
        SequencePushMember {
            receiver,
            owner,
            element,
        },
    );
    output.deferred.remove(&node);
    Ok(true)
}

fn select_query(
    s: &mut Session<'_>,
    output: &mut MemberTable,
    field: &ast::FieldAccessExpression,
    owner: TypeId,
) -> Result<bool, MemberErrorKind> {
    let node = field.node_id().unwrap();
    if output.sequence_queries.contains_key(&node) {
        return Ok(true);
    }
    if !field.type_arguments.is_empty() {
        return Err(MemberErrorKind::FieldTypeArguments);
    }
    let call = s
        .program
        .parent(node)
        .and_then(|n| s.program.node(n))
        .and_then(|n| n.as_any().downcast_ref::<ast::CallExpression>())
        .filter(|c| c.callee.node_id() == Some(node));
    let Some(call) = call else {
        return Err(MemberErrorKind::TypeData(
            "sequence query must be invoked directly".into(),
        ));
    };
    if !call.arguments.is_empty() {
        return Err(MemberErrorKind::TypeData(
            "sequence query expects no arguments".into(),
        ));
    }
    let result = s.builtin(ast::BuiltinTypeKind::Usize);
    let prototype = s
        .types
        .intern(Type::Callable(CallableType {
            declaration: node,
            parameters: vec![],
            partial_parameters: vec![],
            contracts: vec![],
            return_type: result,
            generic_parameters: vec![],
            arguments: vec![],
            is_async: false,
            return_contract: None,
        }))
        .unwrap();
    let known = s.graph.known(prototype);
    s.unify(known, s.inputs[&node].slot, node);
    let receiver = field.receiver.node_id().unwrap();
    s.inputs.get_mut(&node).unwrap().kind = InputKind::Linked(vec![receiver]);
    let kind = if field.field.text == "len" {
        SequenceQueryKind::Length
    } else if field.field.text == "drop_last" {
        let Some(Type::Sequence(item)) = s.types.get(owner) else {
            unreachable!()
        };
        SequenceQueryKind::DropLast(*item)
    } else {
        SequenceQueryKind::Capacity
    };
    output.sequence_queries.insert(
        node,
        SequenceQueryMember {
            receiver,
            owner,
            kind,
        },
    );
    output.deferred.remove(&node);
    Ok(true)
}

/// Bind the std implementation like a receiver call. Both array forms use
/// the same body, with the original storage and item types substituted.
pub(crate) fn array_factory(
    s: &mut Session<'_>,
    node: NodeId,
    owner: TypeId,
    item: TypeId,
) -> Result<CallTyping, MemberErrorKind> {
    let program = s.program;
    let missing = || {
        MemberErrorKind::TypeData(
            "array iteration requires std::array from a matching Corbo standard library".into(),
        )
    };
    let std = program.module_id("std").ok_or_else(missing)?;
    let module = program.module_id("std::array").ok_or_else(missing)?;
    if program.module_packages.get(&module) != Some(&std) {
        return Err(missing());
    }
    let root = program.module_root(module).ok_or_else(missing)?;
    let scope = program
        .declared_symbols(root)
        .and_then(|ids| ids.first())
        .and_then(|id| program.symbols().symbol(*id))
        .and_then(|symbol| symbol.member_scope)
        .ok_or_else(missing)?;
    let symbol = program
        .symbols()
        .lookup_local(scope, "iter")
        .ok_or_else(missing)?;
    let signature = program.signature(symbol).ok_or_else(missing)?;
    let [source, element] = signature.generic_parameters.as_slice() else {
        return Err(missing());
    };
    let [input] = signature.parameters.as_slice() else {
        return Err(missing());
    };
    if input.ty.type_id() != Some(*source) || signature.is_async || input.contract.retain {
        return Err(missing());
    }
    let mut substitution = Substitution::default();
    for (&formal, actual) in [source, element].into_iter().zip([owner, item]) {
        let parameter = s
            .types
            .get(formal)
            .and_then(Type::symbol)
            .ok_or_else(missing)?;
        substitution.insert(parameter, actual);
    }
    let return_type = substitution
        .apply(&mut s.types, signature.return_type.ok_or_else(missing)?)
        .map_err(|e| MemberErrorKind::TypeData(e.to_string()))?;
    Ok(CallTyping {
        node_id: node,
        callee: node,
        declaration: signature.declaration,
        parameters: vec![owner],
        contracts: vec![input.contract],
        return_type,
        return_contract: Some(signature.return_contract.clone()),
        substitution,
    })
}
