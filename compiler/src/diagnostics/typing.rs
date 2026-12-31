//! Convert typed failures while the private type draft still owns its identities.
use super::DiagnosticCode::{self, *};
use crate::{
    Program,
    ast::NodeId,
    symbol::SymbolId,
    types::{Type, TypeId},
};

pub(crate) fn type_name(p: &Program, id: TypeId) -> String {
    let list = |v: &[TypeId]| {
        v.iter()
            .map(|&x| type_name(p, x))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match p.types().get(id) {
        Some(Type::Builtin(b)) => format!("{b:?}").to_lowercase(),
        Some(Type::Unit) => "()".into(),
        Some(Type::Array(t, n)) => format!("[{}; {n}]", type_name(p, *t)),
        Some(Type::Sequence(t)) => format!("[{}]", type_name(p, *t)),
        Some(Type::StaticAddress(t)) => format!("StaticAddress<{}>", type_name(p, *t)),
        Some(Type::UnsafeAddress(t)) => format!("UnsafeAddress<{}>", type_name(p, *t)),
        Some(Type::Address(t)) => format!("Address<{}>", type_name(p, *t)),
        Some(Type::Tuple(items)) => format!("({})", list(items)),
        Some(Type::Partial { base, .. }) => format!("partial {}", type_name(p, *base)),
        Some(Type::Future(f)) => format!("Future<{}>", type_name(p, f.return_type)),
        Some(Type::Callable(f)) => format!(
            "fn({}) {}",
            list(&f.parameters),
            type_name(p, f.return_type)
        ),
        Some(
            Type::Enum { symbol, arguments }
            | Type::Struct { symbol, arguments }
            | Type::Parameter { symbol, arguments },
        ) => {
            let mut s = name(p, *symbol);
            if !arguments.is_empty() {
                s.push_str(&format!("<{}>", list(arguments)))
            }
            s
        }
        None => "unknown type".into(),
    }
}
fn name(p: &Program, id: SymbolId) -> String {
    p.symbols()
        .symbol(id)
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "this declaration".into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Detail(pub DiagnosticCode, pub String, pub Option<NodeId>);
pub(crate) trait Explain {
    fn explain(&self, p: &Program) -> Detail;
}
fn msg(code: DiagnosticCode, text: impl Into<String>) -> Detail {
    Detail(code, text.into(), None)
}
fn related(p: &Program, id: SymbolId, code: DiagnosticCode, text: impl Into<String>) -> Detail {
    Detail(
        code,
        text.into(),
        p.symbols()
            .name_node(id)
            .or_else(|| p.symbols().symbol(id).map(|s| s.declaration)),
    )
}
fn arity(expected: usize, actual: usize) -> Detail {
    msg(
        E0305,
        format!(
            "expected {expected} argument{}, found {actual}",
            if expected == 1 { "" } else { "s" }
        ),
    )
}
fn generic(expected: usize, actual: usize) -> Detail {
    msg(
        E0302,
        format!(
            "expected {expected} type argument{}, found {actual}",
            if expected == 1 { "" } else { "s" }
        ),
    )
}
/// A few inference callbacks carry existing prose instead of a typed reason.
/// Keep their useful detail but never publish debug dumps or source prefixes.
pub(super) fn prose<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    let mut m = s;
    while let Some((a, rest)) = m.split_once(':')
        && a.parse::<usize>().is_ok()
        && let Some((b, tail)) = rest.split_once(": ")
        && b.parse::<usize>().is_ok()
    {
        m = tail;
    }
    if m.is_empty()
        || m.contains(" { ")
        || m.contains("Id(")
        || m.contains("callable@")
        || m.contains("Some(")
        || m.contains("None)")
        || m.contains("(\"")
        || m.contains("namespace:")
        || m.contains("[:")
    {
        fallback
    } else {
        m
    }
}
macro_rules! explain {
    ($kind:path,$e:ident,$p:ident,$body:expr) => {
        impl Explain for $kind {
            fn explain(&self, $p: &Program) -> Detail {
                use $kind::*;
                let $e = self;
                $body
            }
        }
    };
}
explain!(
    crate::expression_typer::ExpressionTypeErrorKind,
    e,
    p,
    match e {
        TypeMismatch { expected, actual } =>
            msg(E0301, format!("expected {expected}, found {actual}")),
        ExpectedTuple { actual } => msg(E0301, format!("expected a tuple, found {actual}")),
        TupleArity { expected, actual } => msg(
            E0301,
            format!("expected {expected} tuple elements, found {actual}")
        ),
        InvalidTupleArity(n) => msg(
            E0301,
            format!("a tuple needs at least two elements, found {n}")
        ),
        NumericType { actual, .. } => msg(
            E0301,
            format!("the numeric literal cannot have type {actual}")
        ),
        NotValue(id) => related(p, *id, E0301, format!("`{}` is not a value", name(p, *id))),
        RecursiveType => msg(E0308, "the inferred type depends on itself"),
        _ => msg(E0308, "cannot determine the type of this expression"),
    }
);
explain!(
    crate::member_resolver::MemberErrorKind,
    e,
    p,
    match e {
        PrivateMember(id) => related(
            p,
            *id,
            E0304,
            format!("`{}` is private to its defining module", name(p, *id))
        ),
        UnknownMember { owner, name: n } => related(
            p,
            *owner,
            E0303,
            format!("`{}` has no member `{n}`", name(p, *owner))
        ),
        UnselectedField(id) => related(
            p,
            *id,
            E0303,
            format!("field `{}` is outside this partial selection", name(p, *id))
        ),
        NotInstanceMember(id) => related(
            p,
            *id,
            E0303,
            format!("`{}` requires type-level access", name(p, *id))
        ),
        FieldTypeArguments => msg(E0302, "a field cannot take type arguments"),
        NotNamespace(s) => msg(
            E0303,
            format!("`{}` has no such member", prose(s, "this receiver"))
        ),
        InvalidGenericArguments(id) => related(
            p,
            *id,
            E0302,
            format!("invalid type arguments for `{}`", name(p, *id))
        ),
        MissingSignature(id) | MissingType(id) => related(
            p,
            *id,
            E0308,
            format!("cannot determine the type of `{}`", name(p, *id))
        ),
        TypeData(s) | Operator(s) | IncompatibleRequirements(s) => msg(
            E0303,
            prose(s, "cannot resolve this member on the receiver")
        ),
        _ => msg(E0303, "cannot resolve this member on the receiver"),
    }
);
explain!(
    crate::operator_typer::OperatorTypeErrorKind,
    e,
    p,
    match e {
        Constraint(c) => c.explain(p),
        InvalidOperands { operands, .. } => msg(
            E0306,
            format!("operator cannot be applied to {}", operands.join(" and "))
        ),
        _ => msg(E0306, "cannot infer the operand types for this operator"),
    }
);
explain!(
    crate::call_typer::CallErrorKind,
    e,
    p,
    match e {
        Arity { expected, actual } => arity(*expected, *actual),
        CannotInfer(_) => msg(E0308, "cannot infer the type arguments of this call"),
        NotCallable(s) => msg(E0305, format!("{} is not callable", prose(s, "this value"))),
        Member(e) => e.explain(p),
        Callable(e) => e.explain(p),
        Constraint(s) | Value(s) | Operator(s) => {
            let text = prose(s, "the arguments do not satisfy this call's requirements");
            msg(
                if text.starts_with("expected ") {
                    E0301
                } else {
                    E0305
                },
                text,
            )
        }
        _ => msg(E0305, "cannot determine the signature of this call"),
    }
);
explain!(
    crate::callable_resolver::CallableErrorKind,
    e,
    _p,
    match e {
        GenericArity { expected, actual } => generic(*expected, *actual),
        ReceiverType => msg(E0301, "the receiver type does not match the method"),
        TypeData(s) | Operator(s) => msg(E0305, prose(s, "cannot resolve this callable")),
        _ => msg(E0305, "cannot resolve this callable"),
    }
);
explain!(
    crate::partial_resolver::PartialFieldErrorKind,
    e,
    p,
    match e {
        UnknownField { owner, name: n } => related(
            p,
            *owner,
            E0303,
            format!("`{}` has no field `{n}`", name(p, *owner))
        ),
        PrivateField { symbol, .. } => related(
            p,
            *symbol,
            E0304,
            format!("field `{}` is private", name(p, *symbol))
        ),
        NotStruct { type_name } => msg(E0302, format!("cannot select fields of {type_name}")),
        NotField(id) => related(p, *id, E0303, format!("`{}` is not a field", name(p, *id))),
        InvalidGenericArguments {
            expected, actual, ..
        } => generic(*expected, *actual),
        _ => msg(E0302, "cannot resolve this partial type"),
    }
);
explain!(
    crate::type_resolver::TypeResolutionErrorKind,
    e,
    p,
    match e {
        InvalidArrayLength(s) => msg(E0302, prose(s, "invalid fixed array length")),
        DuplicateConstructor(id) => related(
            p,
            *id,
            E0302,
            "duplicate constructor with the same parameter types"
        ),
        InvalidStorage(s) => msg(E0302, prose(s, "invalid storage declaration")),
        InvalidExtern(reason) => msg(E0302, *reason),
        InvalidLifecycle(reason) => msg(E0417, *reason),
        InvalidInheritance(reason) => msg(E0407, *reason),
        InvalidReturnRelationship => msg(
            E0407,
            "invalid relationship between this return type and its inputs"
        ),
        ReturnField(f) => f.explain(p),
        NotTypeSymbol(id) => related(p, *id, E0302, format!("`{}` is not a type", name(p, *id))),
        MissingSelfOwner => msg(E0302, "Self needs an enclosing type"),
        RecursiveGenericDeclaration(id) => related(p, *id, E0302, "recursive generic declaration"),
        ExpectedTupleType => msg(E0301, "expected a tuple type"),
        AddressArity(n) => generic(1, *n),
        FutureArity { expected, actual } => generic(*expected, *actual),
        TupleBindingArity { bindings, types } => msg(
            E0301,
            format!("the tuple has {types} types and {bindings} bindings")
        ),
        _ => msg(E0302, "cannot resolve the declared type"),
    }
);
explain!(
    crate::generic_resolver::GenericErrorKind,
    e,
    p,
    match e {
        Arity {
            expected, actual, ..
        } => generic(*expected, *actual),
        CyclicKind(id) => related(p, *id, E0302, "cyclic generic parameter declaration"),
        _ => msg(E0302, "the generic arguments do not match this declaration"),
    }
);
explain!(
    crate::feature_checker::FeatureErrorKind,
    e,
    p,
    match e {
        TypeRestriction {
            parameter,
            restriction,
        } => Detail(
            E0302,
            format!(
                "the supplied type is outside the allowed types for `{}`",
                name(p, *parameter)
            ),
            Some(*restriction)
        ),
        Unsatisfied {
            parameter,
            alternatives,
        } => {
            use crate::feature_checker::MemberMismatch;
            let mut reasons = vec![];
            for m in alternatives.iter().flat_map(|a| &a.members) {
                let reason = match m.reason {
                    MemberMismatch::MissingMember => "missing method",
                    MemberMismatch::Contract => "incompatible parameter contract for",
                    MemberMismatch::PrivateMember => "private method",
                    _ => "incompatible signature for",
                };
                reasons.push(format!("{reason} `{}`", name(p, m.requirement)));
            }
            related(
                p,
                *parameter,
                E0310,
                format!(
                    "feature requirement for `{}` is unsatisfied. {}",
                    name(p, *parameter),
                    reasons.join(", ")
                ),
            )
        }
        _ => msg(E0310, "cannot verify this feature requirement"),
    }
);
explain!(
    crate::numeric_validator::NumericErrorKind,
    e,
    p,
    match e {
        IntegerOverflow { ty } | FloatOverflow { ty } => msg(
            E0307,
            format!(
                "numeric overflow. This literal does not fit {}",
                type_name(p, *ty)
            )
        ),
        _ => msg(E0307, "invalid numeric literal"),
    }
);
explain!(
    crate::body_typer::BodyErrorKind,
    e,
    _p,
    match e {
        Instantiation(reasons) => msg(
            E0302,
            reasons
                .iter()
                .map(|s| prose(s, "the concrete type arguments fail a body requirement"))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        NominalOperator => msg(E0306, "operators on nominal types are unsupported"),
        RecursiveExpansion => msg(
            E0302,
            "recursive specialization generates an unbounded sequence of types"
        ),
        _ => msg(E0308, "cannot resolve this generic body"),
    }
);
