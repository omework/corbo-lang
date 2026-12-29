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

/// Shared guidance for member selection, generic waits and result mismatches.
pub(crate) const WAIT_HELP: &str = "Use `.await` inside an async body and propagate async through waiting callers. In synchronous code, launch transferable work with `babi::spawn` and join the task handle.";

pub(crate) fn wait_error(message: &str) -> String {
    format!("{message}. {WAIT_HELP}")
}

/// A launch handle uses the same frame machinery as a lazy Future. Its
/// identity comes from the resolved std launch signature, including when a
/// caller forwards the handle through a generic parameter.
fn launch_result(program: &crate::Program, declaration: ast::NodeId) -> Option<ast::NodeId> {
    let adapter = program
        .symbols()
        .symbol(program.signature_of(declaration)?.symbol)?;
    if !["std::babi", "std::thread"]
        .iter()
        .any(|path| program.module_id(path) == Some(adapter.module))
    {
        return None;
    }
    let spawn = program.symbols().lookup_local(adapter.scope_id, "spawn")?;
    let result = program.signature(spawn)?.return_type?;
    let Type::Future(handle) = program.types().get(result)? else {
        return None;
    };
    Some(handle.declaration)
}

pub(crate) fn check_join(program: &crate::Program, declaration: ast::NodeId) -> Result<(), String> {
    if launch_result(program, declaration) == Some(declaration) {
        return Ok(());
    }
    Err(wait_error("a Future has no `join()` method"))
}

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
    check_join(s.program, future.declaration).map_err(MemberErrorKind::TypeData)?;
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
        || sig.return_clauses.is_some()
        || sig.return_contract.caller_scoped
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
