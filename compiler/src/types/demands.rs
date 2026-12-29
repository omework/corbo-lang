//! Bidirectional callable context from saved generic-body constraints. This only
//! contributes equations; the concrete body pass still validates the body.
use crate::{
    ast::{self, Identified, NodeId},
    symbol::SymbolId,
    types::{
        CallableType, Type,
        inference::{InputKind, Session, Slot},
    },
};
use std::collections::HashMap;

/// A stored callback is invoked later, in a method of the returned value.
/// Record positions in that value's generic arguments, never session slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CallbackUse {
    callable: usize,
    inputs: Vec<usize>,
    output: usize,
}

/// Recognize a typed equation such as `let y: U = self.action(x);` where
/// the types of action, x and y are parameters of the enclosing struct.
pub(crate) fn callback_use(
    s: &mut Session<'_>,
    call: &ast::CallExpression,
) -> Option<(SymbolId, CallbackUse)> {
    let program = s.program;
    let node = call.node_id()?;
    let method = program.signature_of(program.callable_of(node)?)?;
    let receiver = method.receiver.as_ref()?.ty.type_id()?;
    let Type::Struct { symbol, arguments } = program.types().get(receiver)? else {
        return None;
    };
    if arguments.is_empty() {
        return None;
    }
    let mut position = |n| {
        let ty = s.graph.resolve(s.inputs.get(&n)?.slot, &mut s.types)?;
        arguments.iter().position(|t| *t == ty)
    };
    let output = position(node)?;
    let callable = position(call.callee.node_id()?)?;
    let inputs = call
        .arguments
        .iter()
        .map(|arg| position(arg.value.node_id()?))
        .collect::<Option<Vec<_>>>()?;
    Some((
        *symbol,
        CallbackUse {
            callable,
            inputs,
            output,
        },
    ))
}

/// A use instantiated with slots in the current call graph. Nested
/// expressions can supply the callback after the factory call was visited.
pub(crate) struct PendingCallback {
    node: NodeId,
    callable: Slot,
    inputs: Vec<Slot>,
    output: Slot,
}

pub(crate) fn stored_callbacks(
    s: &mut Session<'_>,
    callee: &CallableType,
    result: Slot,
    node: NodeId,
    pending: &mut Vec<PendingCallback>,
) {
    let program = s.program;
    let Some(signature) = program.signature_of(callee.declaration) else {
        return;
    };
    let Some(Type::Struct { symbol, arguments }) =
        signature.return_type.and_then(|t| program.types().get(t))
    else {
        return;
    };
    let Some(uses) = program.callable_types().callback_uses.get(symbol) else {
        return;
    };
    let Some((_, slots)) = s.graph.nominal_parts(result, &s.types) else {
        return;
    };
    for usage in uses {
        // Only a factory exposing both binders connects the actual callback
        // to an output. A concrete holder does not create an inference rule.
        if !signature
            .generic_parameters
            .contains(&arguments[usage.output])
            || !signature
                .generic_parameters
                .contains(&arguments[usage.callable])
        {
            continue;
        }
        pending.push(PendingCallback {
            node,
            callable: slots[usage.callable],
            inputs: usage.inputs.iter().map(|&i| slots[i]).collect(),
            output: slots[usage.output],
        });
    }
}

/// Apply each equation once, as soon as the callback interface is known.
/// Its slots can still be open, including numeric results awaiting context.
pub(crate) fn constrain_stored(
    s: &mut Session<'_>,
    pending: &mut Vec<PendingCallback>,
) -> Result<bool, (NodeId, String)> {
    let before = pending.len();
    let mut index = 0;
    while index < pending.len() {
        let slot = pending[index].callable;
        let Some((callback, inputs, output)) = s.graph.callable_parts(slot, &s.types) else {
            if let Some(ty) = s.graph.resolve(slot, &mut s.types)
                && !matches!(s.types.get(ty), Some(Type::Parameter { .. }))
            {
                return Err((
                    pending[index].node,
                    format!("expected a callable, found {}", s.type_name(ty)),
                ));
            }
            index += 1;
            continue;
        };
        let usage = pending.swap_remove(index);
        if !callback.generic_parameters.is_empty() || callback.is_async {
            continue;
        }
        if inputs.len() != usage.inputs.len() {
            return Err((
                usage.node,
                "callback arity does not match its use in the returned type".into(),
            ));
        }
        for (input, argument) in inputs.into_iter().zip(usage.inputs) {
            s.unify(input, argument, usage.node);
        }
        s.unify(usage.output, output, usage.node);
    }
    Ok(before != pending.len())
}

/// Delayed equation for a wait whose future may be supplied by another
/// generic call in the same expression. An ordinary nominal join is left
/// to method selection. Only await requires a future unconditionally.
pub(crate) struct PendingWait {
    node: NodeId,
    input: Slot,
    output: Slot,
    kind: WaitKind,
}

enum WaitKind {
    Await,
    Join,
}

pub(crate) fn constrain_waits(
    s: &mut Session<'_>,
    waits: &mut Vec<PendingWait>,
) -> Result<bool, (NodeId, String)> {
    let before = waits.len();
    let mut i = 0;
    while i < waits.len() {
        let wait = &waits[i];
        if let Some((declaration, result)) = s.graph.future_parts(wait.input, &s.types) {
            if matches!(wait.kind, WaitKind::Join) {
                super::future_ops::check_join(s.program, declaration)
                    .map_err(|message| (wait.node, message))?;
            }
            s.unify(result, wait.output, wait.node);
            waits.swap_remove(i);
        } else if let Some(ty) = s.graph.resolve(wait.input, &mut s.types)
            && !super::inference::dependent(&s.types, ty)
        {
            if matches!(wait.kind, WaitKind::Await) {
                return Err((
                    wait.node,
                    format!("expected a future, found {}", s.type_name(ty)),
                ));
            }
            waits.swap_remove(i);
        } else {
            i += 1;
        }
    }
    Ok(before != waits.len())
}

/// A factory can return a named generated future. Import only the typed
/// wait and callback equations from the future's saved inference graph.
/// No body execution or recursive generic instantiation takes place here.
fn deferred_demands(
    s: &mut Session<'_>,
    callee: &CallableType,
    environment: &HashMap<SymbolId, Slot>,
    waits: &mut Vec<PendingWait>,
    callbacks: &mut Vec<PendingCallback>,
) {
    let program = s.program;
    let Some(plan) = program.expression_types().inference.as_deref() else {
        return;
    };
    let mut env = HashMap::new();
    for &(symbol, ty) in &callee.arguments {
        env.insert(symbol, s.graph.instantiate(ty, environment, &s.types));
    }
    let mut memo = HashMap::new();
    let mut nodes: Vec<_> = plan
        .inputs
        .keys()
        .copied()
        .filter(|&n| within(program, n, callee.declaration))
        .collect();
    nodes.sort();
    for node in nodes {
        let syntax = program.node(node).unwrap().as_any();
        let mut import = |n| {
            s.graph
                .import(&plan.graph, plan.inputs[&n].slot, &env, &s.types, &mut memo)
        };
        if let Some(wait) = syntax.downcast_ref::<ast::AwaitExpression>() {
            waits.push(PendingWait {
                node,
                input: import(wait.operand.node_id().unwrap()),
                output: import(node),
                kind: WaitKind::Await,
            });
        } else if let Some(call) = syntax.downcast_ref::<ast::CallExpression>()
            && let ast::Expression::Name(name) = &*call.callee
            && let Some(symbol) = program.symbol_of(name.node_id().unwrap())
            && program
                .signature_of(callee.declaration)
                .is_some_and(|sig| sig.parameters.iter().any(|param| param.symbol == symbol))
        {
            callbacks.push(PendingCallback {
                node,
                callable: import(call.callee.node_id().unwrap()),
                inputs: call
                    .arguments
                    .iter()
                    .map(|arg| import(arg.value.node_id().unwrap()))
                    .collect(),
                output: import(node),
            });
        }
    }
}

pub(crate) fn callbacks(
    s: &mut Session<'_>,
    declaration: NodeId,
    variables: &HashMap<SymbolId, Slot>,
    waits: &mut Vec<PendingWait>,
    pending: &mut Vec<PendingCallback>,
) -> Result<(), (NodeId, String)> {
    let Some(plan) = s.program.expression_types().inference.as_deref() else {
        return Ok(());
    };
    let program = s.program;
    let mut memo = HashMap::new();
    let mut environment = HashMap::new();
    for (symbol, ty) in s.environment.iter() {
        environment.insert(symbol, s.graph.known(ty));
    }
    environment.extend(variables.iter().map(|(&s, &v)| (s, v)));
    let mut nodes: Vec<_> = plan
        .inputs
        .keys()
        .copied()
        .filter(|&n| within(program, n, declaration))
        .collect();
    nodes.sort();
    for &node in &nodes {
        let input = &plan.inputs[&node];
        if let InputKind::Literal(Some(kind)) = input.kind {
            let slot = s
                .graph
                .import(&plan.graph, input.slot, &environment, &s.types, &mut memo);
            s.demand_numeric.push((node, slot, kind));
        }
    }
    for node in nodes {
        let Some(call) = program
            .node(node)
            .unwrap()
            .as_any()
            .downcast_ref::<ast::CallExpression>()
        else {
            continue;
        };
        // Import a generic wait equation once the concrete receiver is a
        // generated future. Ordinary user methods still use their signatures.
        if let ast::Expression::FieldAccess(field) = &*call.callee
            && field.field.text == "join"
            && call.arguments.is_empty()
        {
            let receiver = field.receiver.node_id().unwrap();
            let input = s.graph.import(
                &plan.graph,
                plan.inputs[&receiver].slot,
                &environment,
                &s.types,
                &mut memo,
            );
            let expected = s.graph.import(
                &plan.graph,
                plan.inputs[&node].slot,
                &environment,
                &s.types,
                &mut memo,
            );
            waits.push(PendingWait {
                node,
                input,
                output: expected,
                kind: WaitKind::Join,
            });
        }
        let callee = call.callee.node_id().unwrap();
        let slot = if let Some(value) = program.callable_types().get(callee)
            && matches!(s.types.get(value.ty),Some(Type::Callable(c)) if c.is_async)
        {
            s.graph.instantiate(value.ty, &environment, &s.types)
        } else {
            s.graph.import(
                &plan.graph,
                plan.inputs[&callee].slot,
                &environment,
                &s.types,
                &mut memo,
            )
        };
        let Some((c, parameters, result)) = s.graph.callable_parts(slot, &s.types) else {
            continue;
        };
        if !c.generic_parameters.is_empty() {
            continue;
        }
        if parameters.len() != call.arguments.len() {
            return Err((
                node,
                "callback arity does not match its use in the generic body".into(),
            ));
        }
        for (&parameter, arg) in parameters.iter().zip(&call.arguments) {
            let argument = s.graph.import(
                &plan.graph,
                plan.inputs[&arg.value.node_id().unwrap()].slot,
                &environment,
                &s.types,
                &mut memo,
            );
            s.unify(parameter, argument, node);
        }
        let expected = s.graph.import(
            &plan.graph,
            plan.inputs[&node].slot,
            &environment,
            &s.types,
            &mut memo,
        );
        if c.is_async {
            if program
                .signature_of(c.declaration)
                .is_some_and(|sig| sig.receiver.is_some())
            {
                continue;
            }
            deferred_demands(s, &c, &environment, waits, pending);
            let prototype = s.types.intern(Type::Future(c)).unwrap();
            let future = s.graph.instantiate(prototype, &environment, &s.types);
            s.unify(future, expected, node);
        } else {
            s.unify(result, expected, node);
        }
    }
    Ok(())
}
fn within(program: &crate::program::Program, node: NodeId, root: NodeId) -> bool {
    program.within(node, root) && program.callable_of(node) == program.callable_of(root)
}
