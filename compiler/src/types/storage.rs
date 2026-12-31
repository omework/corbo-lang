//! Resolve storage construction once. An instance operation publishes one
//! element and returns unit. An independent alias returns the provider.
//! Both forward the selected constructor's real parameter contracts.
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
pub(crate) struct Independent {
    pub field: SymbolId,
    pub element: TypeId,
    pub option: SymbolId,
    pub some: SymbolId,
    pub none: SymbolId,
}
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
    let Some((parameters, contracts, partial_parameters, constructor)) =
        initializer(s, output, node, call, element)?
    else {
        return Ok(true);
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

type Initializer = (
    Vec<TypeId>,
    Vec<ParameterContract>,
    Vec<(usize, PartialTypeSignature)>,
    Option<CallTyping>,
);

/// Instance providers and independent constructors share the exact same
/// overload selection, module visibility and parameter contract checks.
fn initializer(
    s: &mut Session<'_>,
    output: &mut MemberTable,
    node: ast::NodeId,
    call: &ast::CallExpression,
    element: TypeId,
) -> Result<Option<Initializer>, Error> {
    let program = s.program;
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
                return Ok(None);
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

    Ok(Some((
        parameters,
        contracts,
        partial_parameters,
        constructor,
    )))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Construct,
    Resolve,
    IntoStatic,
    Free,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Allocation {
    pub op: Access,
    pub variants: (SymbolId, SymbolId),
    pub field: SymbolId,
    pub element: TypeId,
    pub constructor: Option<CallTyping>,
}

/// Return false when a generic application or overloaded initializer is
/// awaiting concrete arguments in the ordinary inference worklist.
pub(super) fn allocation(
    s: &mut Session<'_>,
    members: &mut MemberTable,
    calls: &mut CallTable,
    call: &ast::CallExpression,
) -> Result<bool, String> {
    let program = s.program;
    let ast::Expression::Name(name) = &*call.callee else {
        return Ok(true);
    };
    let node = name.node_id().unwrap();
    let access = program.resolutions().allocation_ops.get(&node).copied();
    let alias = program
        .symbol_of(node)
        .and_then(|sym| program.signatures().independent_aliases.get(&sym));
    if alias.is_none() && access.is_none() {
        return Ok(true);
    }
    let owner = if let Some(&symbol) = alias {
        let segment = name
            .path
            .segments
            .iter()
            .rev()
            .nth(1)
            .ok_or("expected provider type")?;
        let owner = program
            .generics()
            .application(segment.node_id().unwrap())
            .map(|a| a.ty)
            .or_else(|| program.type_of_symbol(symbol))
            .ok_or("missing provider type")?;
        s.contextual_type(owner)
    } else {
        let [arg] = call.arguments.as_slice() else {
            return Err("expected one !auto provider".into());
        };
        let Some(ty) = s
            .graph
            .resolve(s.inputs[&arg.value.node_id().unwrap()].slot, &mut s.types)
        else {
            return Ok(false);
        };
        ty
    };
    let Some(Type::Struct { symbol, arguments }) = s.types.get(owner) else {
        return Err("expected an !auto provider".into());
    };
    let provider = program
        .signatures()
        .independent
        .get(symbol)
        .ok_or("expected an !auto provider")?;
    let sub = specialization(s, *symbol, arguments);
    let element = sub
        .apply(&mut s.types, provider.element)
        .map_err(|e| e.to_string())?;
    let op = access.unwrap_or(Access::Construct);
    let explicit = &name.path.segments.last().unwrap().type_arguments;
    let (parameters, contracts, partial_parameters, constructor, return_type) =
        if op == Access::Construct {
            if !explicit.is_empty() {
                return Err("supply type arguments on the storage provider".into());
            }
            if inference::dependent(&s.types, element) {
                return Ok(false);
            }
            let Some((params, contracts, partial, ctor)) =
                initializer(s, members, node, call, element).map_err(|e| match e {
                    Error::TypeData(message) => message,
                    Error::PrivateMember(_) => {
                        "the target constructor is private to its defining module".into()
                    }
                    _ => "cannot resolve the target constructor signature".into(),
                })?
            else {
                return Ok(false);
            };
            (params, contracts, partial, ctor, owner)
        } else {
            let result = if op == Access::Resolve {
                let [target] = explicit.as_slice() else {
                    return Err("expected runtime::resolve<T>(provider)".into());
                };
                let t = program
                    .type_of(target.node_id().unwrap())
                    .ok_or("missing resolve target")?;
                if s.contextual_type(t) != element {
                    return Err("resolution requires the provider's target type".into());
                }
                s.types
                    .intern(Type::Address(element))
                    .map_err(|e| e.to_string())?;
                s.types
                    .intern(Type::Enum {
                        symbol: provider.option,
                        arguments: vec![element],
                    })
                    .unwrap()
            } else if op == Access::IntoStatic {
                // Only the provider's consuming method can export its private
                // key. A temporary acquisition would leave another live handler.
                let arg = call.arguments[0].value.node_id().unwrap();
                let method = std::iter::successors(program.parent(node), |&n| program.parent(n))
                    .find_map(|n| program.signatures().function_at(n));
                if !explicit.is_empty()
                    || !method.is_some_and(|m| {
                        m.drops
                            && m.receiver
                                .as_ref()
                                .is_some_and(|r| Some(r.symbol) == program.symbol_of(arg))
                    })
                {
                    return Err("a static handoff requires the receiver of a consuming method".into());
                }
                s.types
                    .intern(Type::StaticAddress(element))
                    .map_err(|e| e.to_string())?
            } else {
                if !explicit.is_empty() {
                    return Err("free takes no type arguments".into());
                }
                s.types.intern(Type::Unit).unwrap()
            };
            (
                vec![owner],
                vec![ParameterContract {
                    read: false,
                    retain: false,
                    send: false,
                }],
                vec![],
                None,
                result,
            )
        };
    let ty = s
        .types
        .intern(Type::Callable(CallableType {
            declaration: node,
            parameters,
            contracts,
            partial_parameters,
            return_type,
            generic_parameters: vec![],
            arguments: vec![],
            is_async: false,
            return_contract: None,
        }))
        .unwrap();
    let known = s.graph.known(ty);
    s.unify(known, s.inputs[&node].slot, node);
    s.inputs.get_mut(&node).unwrap().kind = InputKind::Linked(vec![]);
    calls.allocations.insert(
        call.node_id().unwrap(),
        Allocation {
            op,
            variants: (provider.some, provider.none),
            field: provider.field,
            element,
            constructor,
        },
    );
    Ok(true)
}
