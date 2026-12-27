//! Typed consuming wait. The receiver supplies the generated future identity,
//! capture contracts and the result type, even inside a generic executor.
use super::{
    inference::{InputKind, Session},
    *,
};
use crate::{
    ast::{self, Identified},
    member_resolver::MemberErrorKind,
};

pub(crate) fn select(
    s: &mut Session<'_>,
    output: &mut MemberTable,
    field: &ast::FieldAccessExpression,
    owner: TypeId,
) -> Result<bool, MemberErrorKind> {
    let Some(Type::Future(future)) = s.types.get(owner) else {
        return Ok(false);
    };
    if field.field.text != "join" {
        return Ok(false);
    }
    let node = field.node_id().unwrap();
    if output.joins.contains_key(&node) {
        return Ok(true);
    }
    if !field.type_arguments.is_empty() {
        return Err(MemberErrorKind::FieldTypeArguments);
    }
    if !s
        .program
        .parent(node)
        .and_then(|n| s.program.node(n))
        .and_then(|n| n.as_any().downcast_ref::<ast::CallExpression>())
        .is_some_and(|c| c.callee.node_id() == Some(node))
    {
        return Err(MemberErrorKind::TypeData(
            "join must be invoked directly".into(),
        ));
    }
    let receiver = field.receiver.node_id().unwrap();
    let result = future.return_type;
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
    let callable = s.graph.known(prototype);
    s.unify(callable, s.inputs[&node].slot, node);
    s.inputs.get_mut(&node).unwrap().kind = InputKind::Linked(vec![receiver]);
    output.joins.insert(node, owner);
    output.deferred.remove(&node);
    Ok(true)
}

/// A one-operation executor forwards the caller's acquisition to the typed
/// wait. Save this once during specialization. The caller must see exactly
/// the result of opening the captured inputs, including unit and restitution.
/// A wrapper with additional statements or contracts remains an ordinary call.
pub(crate) fn forwarded_join(
    program: &crate::Program,
    declaration: ast::NodeId,
    calls: &CallTable,
) -> Option<TypeId> {
    if calls.joins.is_empty() {
        return None;
    }
    let sig = program.signature_of(declaration)?;
    let [param] = sig.parameters.as_slice() else {
        return None;
    };
    if sig.is_async
        || sig.receiver.is_some()
        || !param.contract.retain
        || param.contract.read
        || param.contract.send
        || sig.return_contract.caller_scoped
        || sig.return_contract.alternatives
            != [vec![ReturnSource {
                partial: true,
                ..ReturnSource::input(0)
            }]]
    {
        return None;
    }
    let body = &program
        .node(declaration)?
        .as_any()
        .downcast_ref::<ast::FunctionDefinition>()?
        .body;
    if body.tail.is_some() || !body.annotations.is_empty() {
        return None;
    }
    let [ast::Statement::Return(ret)] = body.statements.as_slice() else {
        return None;
    };
    let ast::Expression::Call(join) = ret.value.as_ref()? else {
        return None;
    };
    let ast::Expression::FieldAccess(member) = &*join.callee else {
        return None;
    };
    let ast::Expression::Name(name) = &*member.receiver else {
        return None;
    };
    let node = name.node_id()?;
    let symbol = program.symbol_of(node).or_else(|| {
        program
            .children(node)?
            .iter()
            .find_map(|&n| program.symbol_of(n))
    })?;
    if symbol != param.symbol {
        return None;
    }
    calls.joins.get(&join.node_id()?).copied()
}
