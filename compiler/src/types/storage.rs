//! Resolve a provider operation once. Its public call returns unit, while
//! the two internal calls retain their actual signatures and substitutions.
use super::{
    inference::{InputKind, Session},
    *,
};
use crate::{
    ast::{self, Identified},
    member_resolver::MemberErrorKind as Error,
    symbol::{SymbolId, SymbolKind},
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Provider {
    pub field: SymbolId,
    pub element: TypeId,
    pub offset: SymbolId,
    pub aliases: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Construction {
    pub field: SymbolId,
    pub element: TypeId,
    pub offset: CallTyping,
    pub constructor: Option<CallTyping>,
}

fn specialization(s: &Session<'_>, symbol: SymbolId, arguments: &[TypeId]) -> Substitution {
    let mut sub = Substitution::default();
    for (&formal, &actual) in s
        .program
        .symbols()
        .symbol(symbol)
        .unwrap()
        .generic_parameters
        .iter()
        .zip(arguments)
    {
        sub.insert(formal, actual);
    }
    sub
}

pub(crate) fn select(
    s: &mut Session<'_>,
    output: &mut MemberTable,
    field: &ast::FieldAccessExpression,
    owner: TypeId,
) -> Result<bool, Error> {
    let Some(Type::Struct { symbol, arguments }) = s.types.get(owner) else {
        return Ok(false);
    };
    let program = s.program;
    let Some(provider) = program.signatures().providers.get(symbol) else {
        return Ok(false);
    };
    if field.field.text != "new" && !provider.aliases.contains(&field.field.text) {
        return Ok(false);
    }
    let node = field.node_id().unwrap();
    if output.construction.contains_key(&node) {
        return Ok(true);
    }
    if !field.type_arguments.is_empty() {
        return Err(Error::FieldTypeArguments);
    }
    let call = super::overloads::invocation(program, node)
        .ok_or_else(|| Error::TypeData("storage construction must be invoked directly".into()))?;
    let substitution = specialization(s, *symbol, arguments);
    let element = substitution
        .apply(&mut s.types, provider.element)
        .map_err(|e| Error::TypeData(e.to_string()))?;
    // A generic template cannot select a scalar copy or a particular
    // constructor until its element substitution is concrete.
    if inference::dependent(&s.types, element) {
        return Ok(true);
    }
    let signature = program.signature(provider.offset).unwrap();
    let offset = CallTyping {
        node_id: node,
        callee: node,
        declaration: signature.declaration,
        parameters: vec![],
        contracts: vec![],
        return_type: signature.return_type.unwrap(),
        return_contract: Some(signature.return_contract.clone()),
        substitution,
    };
    let mut partial_parameters = vec![];
    let mut parameters = vec![];
    let mut contracts = vec![];
    let constructor = match s.types.get(element) {
        Some(Type::Struct { symbol, arguments }) => {
            let substitution = specialization(s, *symbol, arguments);
            let scope = program
                .symbols()
                .symbol(*symbol)
                .unwrap()
                .member_scope
                .unwrap();
            let ctor = program
                .symbols()
                .lookup_local(scope, "new")
                .filter(|&id| program.symbols().symbol(id).unwrap().kind == SymbolKind::Constructor)
                .ok_or_else(|| Error::TypeData("stored type requires a constructor".into()))?;
            let Some(ctor) = super::overloads::specialized(s, node, ctor, &substitution)
                .map_err(Error::TypeData)?
            else {
                return Ok(true);
            };
            let data = program.symbols().symbol(ctor).unwrap();
            if data.visibility != ast::Visibility::Public
                && Some(data.module) != program.module_of(node)
            {
                return Err(Error::PrivateMember(ctor));
            }
            let sig = program.signature(ctor).ok_or(Error::MissingType(ctor))?;
            for p in &sig.parameters {
                let mut ty = p.ty.clone();
                super::substitute_signature_type(
                    &substitution,
                    &mut s.types,
                    &mut ty,
                    &mut HashMap::new(),
                )
                .map_err(|e| Error::TypeData(e.to_string()))?;
                let ty = match ty {
                    SignatureType::Resolved(t) => t,
                    SignatureType::Partial(partial) => {
                        partial_parameters.push((parameters.len(), partial.clone()));
                        super::selection::resolve_selection(
                            program,
                            &mut s.types,
                            &mut output.selections,
                            partial,
                        )
                        .map_err(|e| Error::TypeData(e[0].to_string()))?
                        .ok_or(Error::MissingType(ctor))?
                    }
                };
                parameters.push(ty);
                contracts.push(p.contract);
            }
            Some(CallTyping {
                node_id: call.node_id().unwrap(),
                callee: node,
                declaration: sig.declaration,
                parameters: parameters.clone(),
                contracts: contracts.clone(),
                return_contract: Some(sig.return_contract.clone()),
                return_type: element,
                substitution,
            })
        }
        Some(Type::Builtin(kind)) if *kind != ast::BuiltinTypeKind::Str => {
            parameters.push(element);
            contracts.push(ParameterContract {
                read: true,
                retain: false,
                send: false,
            });
            None
        }
        _ => {
            return Err(Error::TypeData(
                "storage construction requires a scalar or a struct constructor".into(),
            ));
        }
    };
    let unit = s.types.intern(Type::Unit).unwrap();
    let prototype = s
        .types
        .intern(Type::Callable(CallableType {
            declaration: node,
            parameters,
            contracts,
            partial_parameters,
            return_type: unit,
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
    output.construction.insert(
        node,
        Construction {
            field: provider.field,
            element,
            offset,
            constructor,
        },
    );
    output.deferred.remove(&node);
    Ok(true)
}
