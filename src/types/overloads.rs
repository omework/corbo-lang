//! Resolve one constructor from the same semantic signatures for static calls
//! and provider aliases. Trial equations stay local to each candidate.
use super::{
    CallableValue, SignatureType, Substitution, Type, TypeId,
    inference::{Graph, Session},
};
use crate::{
    ast::{self, Identified, NodeId},
    program::Program,
    symbol::SymbolId,
};
use std::collections::HashMap;

pub(crate) fn invocation(program: &Program, node: NodeId) -> Option<&ast::CallExpression> {
    program
        .node(program.parent(node)?)?
        .as_any()
        .downcast_ref::<ast::CallExpression>()
        .filter(|c| c.callee.node_id() == Some(node))
}

struct Candidate {
    symbol: SymbolId,
    parameters: Vec<TypeId>,
    generics: Vec<SymbolId>,
    partials: Vec<usize>,
}

pub(super) fn direct(
    s: &mut Session<'_>,
    node: NodeId,
    values: &[CallableValue],
) -> Result<Option<CallableValue>, String> {
    let mut candidates = Vec::new();
    for value in values {
        let ty = s.contextual_callable_type(value.ty);
        let Some(Type::Callable(c)) = s.types.get(ty) else {
            return Err("missing constructor interface".into());
        };
        candidates.push(Candidate {
            symbol: value.symbol.ok_or("missing constructor declaration")?,
            parameters: c.parameters.clone(),
            generics: c.generic_parameters.clone(),
            partials: c
                .partial_parameters
                .iter()
                .map(|(index, _)| *index)
                .collect(),
        });
    }
    let Some(symbol) = select(s, node, candidates)? else {
        return Ok(None);
    };
    let mut value = values
        .iter()
        .find(|item| item.symbol == Some(symbol))
        .unwrap()
        .clone();
    value.ty = s.contextual_callable_type(value.ty);
    Ok(Some(value))
}

/// A provider or a dependent path already has a concrete owner.
pub(super) fn specialized(
    s: &mut Session<'_>,
    node: NodeId,
    first: SymbolId,
    substitution: &Substitution,
) -> Result<Option<SymbolId>, String> {
    let Some(group) = s.program.symbols().constructor_overloads(first) else {
        return Ok(Some(first));
    };
    let mut candidates = Vec::new();
    for &symbol in group {
        let signature = s
            .program
            .signature(symbol)
            .ok_or("missing constructor signature")?;
        let mut parameters = Vec::new();
        let mut partials = vec![];
        for p in &signature.parameters {
            let ty = match &p.ty {
                SignatureType::Resolved(ty) => *ty,
                SignatureType::Partial(partial) => {
                    partials.push(parameters.len());
                    partial.base
                }
            };
            parameters.push(
                substitution
                    .apply(&mut s.types, ty)
                    .map_err(|e| e.to_string())?,
            );
        }
        candidates.push(Candidate {
            symbol,
            parameters,
            generics: vec![],
            partials,
        });
    }
    select(s, node, candidates)
}

fn select(
    s: &mut Session<'_>,
    node: NodeId,
    candidates: Vec<Candidate>,
) -> Result<Option<SymbolId>, String> {
    let call = invocation(s.program, node)
        .ok_or("overloaded new requires a direct call with arguments")?;
    // A generic template cannot commit to an overload until its concrete
    // input and owner types are known. The body pass has that substitution.
    if s.context_root.is_none()
        && (call.arguments.iter().any(|arg| {
            s.graph
                .depends(s.inputs[&arg.value.node_id().unwrap()].slot, &s.types)
        }) || candidates.iter().any(|c| {
            c.generics.is_empty()
                && c.parameters
                    .iter()
                    .any(|&ty| super::inference::dependent(&s.types, ty))
        }))
    {
        s.pending_overloads.remove(&node);
        return Ok(None);
    }
    let mut selected = None;
    let mut private = false;
    let program = s.program;
    let visible = |candidate: &Candidate| {
        let data = program.symbols().symbol(candidate.symbol).unwrap();
        data.visibility == ast::Visibility::Public || Some(data.module) == program.module_of(node)
    };
    for candidate in &candidates {
        if !matches_arguments(s, call, candidate) {
            continue;
        }
        if !visible(candidate) {
            private = true;
            continue;
        }
        if selected.is_some() {
            // Nested calls may still be constraining these arguments. Retry
            // on the next inference iteration, before numeric defaulting.
            s.pending_overloads.insert(node);
            return Ok(None);
        }
        selected = Some(candidate.symbol);
    }
    s.pending_overloads.remove(&node);
    if selected.is_none() {
        if private {
            return Err("matching constructor is private to its defining module".into());
        }
        let signatures = candidates
            .iter()
            .filter(|c| visible(c))
            .map(|candidate| {
                let parameters = candidate
                    .parameters
                    .iter()
                    .map(|&ty| s.type_name(ty))
                    .collect::<Vec<_>>();
                format!("new({})", parameters.join(", "))
            })
            .collect::<Vec<_>>();
        return Err(format!(
            "no matching constructor for {} argument(s). Available signatures: {}",
            call.arguments.len(),
            signatures.join(", ")
        ));
    }
    Ok(selected)
}

fn matches_arguments(
    s: &mut Session<'_>,
    call: &ast::CallExpression,
    candidate: &Candidate,
) -> bool {
    if candidate.parameters.len() != call.arguments.len() {
        return false;
    }
    // Import only the actual argument slots, preserving equalities between
    // arguments. No rejected candidate can constrain a later overload.
    let mut trial = Graph::default();
    let variables = candidate
        .generics
        .iter()
        .map(|&id| (id, trial.unknown()))
        .collect();
    let mut memo = HashMap::new();

    for (i, (&parameter, arg)) in candidate.parameters.iter().zip(&call.arguments).enumerate() {
        let input = &s.inputs[&arg.value.node_id().unwrap()];
        let expected = trial.instantiate(parameter, &variables, &s.types);
        let actual = trial.import(&s.graph, input.slot, &HashMap::new(), &s.types, &mut memo);

        let actual = if candidate.partials.contains(&i) {
            trial.partial_base(actual, &s.types).unwrap_or(actual)
        } else {
            actual
        };
        if let (Some(e), Some(a)) = (
            trial.resolve(expected, &mut s.types),
            trial.resolve(actual, &mut s.types),
        ) && super::compatibility::accepts(&s.types, e, a)
        {
            continue;
        }
        if trial.unify(expected, actual, &s.types).is_err() {
            return false;
        }
    }
    memo.values().all(|&slot| {
        let Some(kind) = trial.numeric_kind(slot) else {
            return true;
        };
        let Some(ty) = trial.resolve(slot, &mut s.types) else {
            return true;
        };
        super::inference::numeric_accepts(kind, &s.types, ty)
    })
}
