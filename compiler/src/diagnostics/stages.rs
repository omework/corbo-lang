use super::{DiagnosticCode::*, *};
use crate::ast::Identified;
use crate::{
    Program,
    ast::{self, Spanned},
    ownership::{ActionKind, ValidationError},
    symbol::SymbolKind,
};
mod resolution;

fn ancestors(p: &Program, n: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    std::iter::successors(Some(n), |&n| p.parent(n))
}
impl Diagnostic {
    fn associate(&mut self, map: &SourceMap, p: &Program, n: NodeId, label: &str) {
        if let Some(node) = p.node(n) {
            self.related(map, n, node.span(), label)
        }
    }
    pub(crate) fn typing(
        map: &SourceMap,
        p: &Program,
        e: crate::type_analysis::TypeAnalysisError,
        file: &Path,
    ) -> Self {
        let typing::Detail(code, message, related) = e.diagnostic;
        let mut d = Self::at(
            map,
            e.node_id,
            e.span,
            code,
            typing::prose(&message, "cannot resolve this type"),
            file,
        );
        if let Some(n) = related {
            d.associate(map, p, n, "requirement declared here")
        }
        if let Some(ctx) = e.context {
            d.associate(map, p, ctx.declaration, "generic definition")
        }
        // Only use recorded syntax and lexical bindings here. A failed
        // inference transaction never publishes a partially typed Program.
        for n in ancestors(p, e.node_id) {
            let Some(node) = p.node(n) else { continue };
            let any = node.as_any();
            if matches!(code, E0301 | E0305)
                && let Some(condition) = any.downcast_ref::<ast::DecompositionCondition>()
                && condition.guard.as_ref().and_then(|expr| expr.node_id()) == Some(e.node_id)
            {
                d.message = "a pattern guard must have type bool".into();
                d.help("Use a Boolean expression after the semicolon, for example value > 10.");
                break;
            }
            if code == E0305 && any.is::<ast::VariantPattern>() {
                d.help("Use Enum::Variant with the declared payloads. Only standard Option and Result allow short variant names in an is condition.");
                break;
            }
            if matches!(code, E0301 | E0305)
                && let Some(g) = any.downcast_ref::<ast::GuaranteeInstruction>()
                && g.condition.node_id() == Some(e.node_id)
            {
                d.help(
                    "Use a bool condition inside guarantee(...), for example guarantee(i != j).",
                );
                break;
            }
            if code == E0303
                && let Some(field) = any.downcast_ref::<ast::FieldAccessExpression>()
            {
                d.primary.location.span = field.field.span;
                if d.message.ends_with(" has no such member") {
                    d.message = d
                        .message
                        .replace("such member", &format!("member `{}`", field.field.text));
                }
                break;
            }
            if matches!(code, E0301 | E0305)
                && let Some(call) = any.downcast_ref::<ast::CallExpression>()
                && let Some(callee) = call.callee.node_id().and_then(|id| p.symbol_of(id))
                && let Some(def) = p
                    .declaration(callee)
                    .and_then(|v| v.as_any().downcast_ref::<ast::FunctionDefinition>())
            {
                let param = call
                    .arguments
                    .iter()
                    .position(|a| a.span().start <= e.span.start && e.span.end <= a.span().end)
                    .and_then(|i| def.header.parameters.get(i));
                if let Some(param) = param {
                    d.related(
                        map,
                        def.node_id.unwrap(),
                        param.span(),
                        "parameter declared here",
                    )
                } else {
                    d.related(
                        map,
                        def.node_id.unwrap(),
                        def.header.span,
                        "function declared here",
                    )
                }
                break;
            }
            if code != E0301 {
                continue;
            }
            if let Some(var) = any.downcast_ref::<ast::VariableDeclaration>() {
                if let Some(t) = &var.ty {
                    d.related(map, n, t.span(), "declared type")
                }
                break;
            }
            if any.is::<ast::ReturnInstruction>() {
                for parent in ancestors(p, n).skip(1) {
                    let Some(v) = p.node(parent) else { continue };
                    let a = v.as_any();
                    if a.is::<ast::ClosureExpression>() {
                        break;
                    }
                    let ty = a
                        .downcast_ref::<ast::FunctionDefinition>()
                        .and_then(|f| f.header.return_type.as_ref())
                        .or_else(|| {
                            a.downcast_ref::<ast::MethodDefinition>()
                                .and_then(|f| f.header.return_type.as_ref())
                        });
                    if let Some(ty) = ty {
                        d.related(map, parent, ty.span(), "declared return type");
                        break;
                    }
                }
                break;
            }
        }
        // The inference callbacks carry prose. Surface their specific wait
        // guidance as a suggestion instead of generic argument-count advice.
        use crate::types::future_ops::WAIT_HELP;
        if let Some(summary) = d.message.strip_suffix(WAIT_HELP) {
            d.message = summary.trim_end().to_owned();
            d.help(WAIT_HELP);
        } else if d.suggestions.is_empty() && code != E0301 {
            d.help(code.explanation())
        }
        d
    }
    pub(crate) fn ownership(
        map: &SourceMap,
        p: &Program,
        e: crate::ownership::OwnershipError,
        file: &Path,
    ) -> Self {
        use ValidationError::*;
        let node = e.node.or(e.declaration).unwrap_or(p.root_node());
        let (code, text) = match &e.error {
            Inactive(_) => (
                E0401,
                "this value is no longer available to its original owner",
            ),
            FalseGuarantee(_) => (E0418, "guarantee is always false on this path"),
            MissingRequired(_) => (
                E0416,
                "required method has not been called before destruction",
            ),
            UninitializedFields(_) => (E0414, "constructor leaves fields uninitialized"),
            UninitializedRead(_) => (E0415, "field read before initialization"),
            Unavailable(_) => (E0402, "this value or a component is unavailable"),
            ScopedEscape => (E0403, "a scoped value would escape its permitted scope"),
            ExistingObligation(_) | UnsettledInput(_) | NoRestitution(_) => {
                (E0404, "this value still owes restitution")
            }
            NoRestitutionOrigin(_) => (E0405, "this value has no owner to receive restitution"),
            OverlappingRegions | UnprovenDisjointness | InvalidUniqueSelection(_) => {
                (E0406, "these acquisitions may overlap")
            }
            ReturnRelationship { .. } => (
                E0407,
                "the returned value violates the declared return relationship",
            ),
            EscapingLocalTarget(_) | DanglingTarget(_) | InvalidLink(_) => {
                (E0408, "the restitution target would no longer exist")
            }
            FieldRestitution(_) => (E0409, "a struct field must be definitively owned (CORE-07)"),
            Bounds(b) => (
                E0410,
                match b {
                    crate::ownership::BoundsError::OutOfBounds => {
                        "selection is outside the initialized bounds"
                    }
                    crate::ownership::BoundsError::Reversed => "range starts after its end",
                    crate::ownership::BoundsError::Overflow => "range exceeds the addressable size",
                },
            ),
            InvalidAddressOrigin => (E0411, "this address does not match the acquired value"),
            DestinationState { .. } => (
                E0412,
                "this destination cannot accept the requested initialization",
            ),
            NotAssignmentPlace(_) => (E0412, "the destination must be an assignable location"),
            InitializationInProgress(_) => {
                (E0412, "cannot use the whole value during construction")
            }
            SelfAssignment => (E0412, "a value cannot be transferred to itself"),
            PartialRetain(_) | RootRequired => {
                (E0404, "cannot permanently transfer part of an owned value")
            }
            ReadOnly(_) | ConstantReadOnly(_) | ConstantAssignment(_) => {
                (E0501, "cannot modify or retain a read-only value")
            }
            ImmutableAddress => (E0502, "cannot reassign an address binding"),
            TypeMismatch { .. } => (E0301, "the ownership operation requires compatible types"),
            ImplementationGap(reason) => (
                E0413,
                typing::prose(reason, "cannot establish this ownership relationship"),
            ),
            _ => (E0413, "cannot verify ownership at this operation"),
        };
        let span = e
            .span
            .or_else(|| p.node(node).map(|v| v.span()))
            .unwrap_or_default();
        // A fallthrough is attributed to the constructor. Highlight its
        // specific overload, while keeping an explicit return at its own site.
        let span = match &e.error {
            UninitializedRead(_) => ancestors(p, node)
                .find_map(|n| {
                    let ast = p.node(n)?.as_any();
                    if let Some(var) = ast.downcast_ref::<ast::VariableDeclaration>() {
                        return Some(var.initializer.span());
                    }
                    let assign = ast.downcast_ref::<ast::Assignment>()?;
                    (assign.operator.kind == ast::AssignmentOperatorKind::Assign
                        && assign
                            .target
                            .projections
                            .iter()
                            .all(|proj| matches!(proj, ast::PlaceProjection::Field(_))))
                    .then(|| assign.value.span())
                })
                .filter(|rhs| span.start < rhs.start)
                .unwrap_or(span),
            UninitializedFields(_) => p
                .node(node)
                .and_then(|n| n.as_any().downcast_ref::<ast::ConstructorDefinition>())
                .map_or(span, |ctor| ctor.name.span()),
            _ => span,
        };
        let mut d = Self::at(
            map,
            node,
            span,
            code,
            e.detail.as_deref().unwrap_or(text),
            file,
        );
        let mut binding = e.binding;
        match e.error {
            UninitializedFields(fields) => {
                d.primary.message = "construction can finish here with missing fields".into();
                for field in fields {
                    if let Some(n) = p.symbols().name_node(field)
                        && let Some(s) = p.symbols().symbol(field)
                    {
                        d.associate(map, p, n, &format!("`self.{}` must be initialized", s.name));
                    }
                }
                d.help(code.explanation());
                return d;
            }
            UninitializedRead(region) => {
                if let Some(crate::ownership::Component::Field(id)) = region.path.last()
                    && let Some(n) = p.symbols().name_node(*id)
                {
                    d.associate(map, p, n, "field declared here");
                }
                d.help(code.explanation());
                return d;
            }
            InitializationInProgress(_) => {
                d.help("Use initialized fields individually inside `new`. The complete value becomes available when the constructor finishes.");
            }
            DestinationState { state, .. } => {
                use crate::ownership::PositionState::*;
                d.primary.message = match state {
                    Uninitialized => "this destination is still uninitialized",
                    PartiallyInitialized => "only part of this destination is initialized",
                    Initialized => "this destination is already initialized",
                    Suspended => "a temporary acquisition masks this destination",
                    Ended => "this destination's lifetime has ended",
                    Inaccessible => "this destination is inaccessible",
                }
                .into();
                if let Some(assign) = p
                    .node(node)
                    .and_then(|n| n.as_any().downcast_ref::<ast::Assignment>())
                {
                    // A stored value may have an anonymous construction label.
                    // The written destination still identifies the caller's binding.
                    if binding.is_none()
                        && assign.target.projections.is_empty()
                        && let ast::OwnershipTarget::Name(name) = &assign.target.base
                    {
                        binding = name.node_id().and_then(|id| p.symbol_of(id));
                        d.message = format!("cannot initialize `{}` here", name.text);
                    }
                    if state == Initialized
                        && assign.operator.kind == ast::AssignmentOperatorKind::Temporary
                    {
                        d.help("Use `=` to replace an owned value. Temporary initialization with `:=` requires an empty destination.");
                    }
                }
            }
            TypeMismatch { expected, actual } => {
                d.message = format!(
                    "expected {}, found {}",
                    typing::type_name(p, expected),
                    typing::type_name(p, actual)
                );
            }
            Bounds(crate::ownership::BoundsError::Reversed) => {
                d.help("Use a start index less than or equal to the exclusive end.");
            }
            ReturnRelationship { declaration, .. } => {
                if let Some(sig) = p.signature_of(declaration) {
                    if let Some(index) = sig.return_contract.inherits
                        && let Some(input) = sig.receiver.iter().chain(&sig.parameters).nth(index)
                        && let Some(source) = p.symbols().symbol(input.symbol)
                    {
                        d.message = format!(
                            "the result must be distinct and inherit the constraints of `{}`",
                            source.name
                        );
                        d.help("Return a descriptor created by a constructor or helper that declares `inherits` for that input on every successful path.");
                    }
                    d.associate(
                        map,
                        p,
                        sig.return_clauses.unwrap_or(sig.header),
                        "return contract declared here",
                    )
                }
            }
            FieldRestitution(s) => {
                if let Some(n) = p.symbols().name_node(s) {
                    d.associate(map, p, n, "field declared here")
                }
            }
            _ => {}
        }
        let symbol = e
            .transfer
            .as_ref()
            .map(|t| t.0)
            .or(binding)
            .or_else(|| ancestors(p, node).find_map(|n| p.symbol_of(n)));
        if let Some(s) = symbol.and_then(|id| p.symbols().symbol(id))
            && matches!(s.kind, SymbolKind::Variable | SymbolKind::Parameter)
        {
            d.associate(
                map,
                p,
                p.symbols().name_node(s.id).unwrap_or(s.declaration),
                &format!("`{}` declared here", s.name),
            );
            if let Some((_, site, kind)) = e.transfer {
                let acquired = kind == ActionKind::Acquire;
                if code == E0401 || code == E0402 {
                    d.message = if acquired {
                        format!("`{}` is temporarily unavailable", s.name)
                    } else {
                        format!("use of moved value `{}`", s.name)
                    };
                    if acquired {
                        d.code = E0402;
                    }
                    d.primary.message = "this use requires ownership".into();
                }
                let effect = if acquired {
                    "temporarily acquired here"
                } else {
                    "ownership transferred here"
                };
                if let Some(var) = p
                    .node(site)
                    .and_then(|v| v.as_any().downcast_ref::<ast::VariableDeclaration>())
                {
                    d.related(map, site, var.initializer.span(), effect);
                } else {
                    d.associate(map, p, site, effect);
                }
                if kind == ActionKind::Retain {
                    let mut consumed_receiver = false;
                    for n in ancestors(p, site) {
                        let Some(call) = p.call_types().get(n) else {
                            continue;
                        };
                        let Some(sig) = p.signature_of(call.declaration) else {
                            continue;
                        };
                        if let Some(args) = p
                            .node(n)
                            .and_then(|a| a.as_any().downcast_ref::<ast::CallExpression>())
                        {
                            let pos = args.arguments.iter().position(|a| {
                                a.span().start <= p.node(site).unwrap().span().start
                                    && a.span().end >= p.node(site).unwrap().span().end
                            });
                            if sig.drops && pos.is_none() {
                                consumed_receiver = true;
                                d.associate(
                                    map,
                                    p,
                                    sig.header,
                                    "this `drops` method consumes its receiver",
                                );
                            } else if let Some(param) = pos
                                .and_then(|i| sig.parameters.get(i))
                                .or(sig.receiver.as_ref())
                                .filter(|x| x.contract.retain)
                            {
                                d.associate(
                                    map,
                                    p,
                                    param.declaration,
                                    "this parameter retains its argument",
                                );
                            }
                        }
                        break;
                    }
                    d.notes.push(if consumed_receiver {
                        "The receiver becomes unavailable when the consuming method is called."
                            .into()
                    } else {
                        "A retain parameter never restitutes its argument.".into()
                    });
                }
            }
        }
        match d.code {
            E0401 => d.help("Use the value before transferring it. If two independent values are needed, clone it before the transfer when supported."),
            E0402 => d.help("Finish the conflicting acquisition first, for example by limiting its owner to a smaller block."),
            E0410 if d.suggestions.is_empty() => d.help("Check the selected index against the initialized length, even when the region has more capacity."),
            _ => {}
        }
        if d.suggestions.is_empty() {
            d.help(d.code.explanation());
        }
        d
    }

    fn suggest_split(
        &mut self,
        map: &SourceMap,
        p: &Program,
        symbol: &crate::symbol::Symbol,
        call: NodeId,
    ) {
        let message = "Bind the call result to a variable first, then apply `?` to that variable.";
        let (Some(file), Some(decl), Some(operand)) =
            (map.source(call), p.node(symbol.declaration), p.node(call))
        else {
            return self.help(message);
        };
        let location = SourceLocation {
            path: file.path.clone(),
            source: Some(file.text.clone()),
            span: operand.span(),
        };
        let Some(expression) = location.text() else {
            return self.help(message);
        };
        let mut name = "result".to_owned();
        for index in 2.. {
            if p.symbols().lookup(symbol.scope_id, &name).is_none() {
                break;
            }
            name = format!("result{index}");
        }
        let start = decl.span();
        // Insert before indentation so the existing declaration remains
        // untouched. Keep inline statements after any preceding code.
        let mut indent: String = file
            .text
            .lines()
            .nth(start.line - 1)
            .unwrap_or_default()
            .chars()
            .take(start.column - 1)
            .collect();
        if !indent.trim().is_empty() {
            indent.clear();
        }
        let width = indent.chars().count();
        let at = start.start - width;
        let insertion = SourceLocation {
            span: Span {
                start: at,
                end: at,
                column: start.column - width,
                ..start
            },
            ..location.clone()
        };
        self.suggestions.push(Suggestion {
            message: message.into(),
            applicability: Applicability::RequiresReview,
            edits: vec![
                TextEdit {
                    location: insertion,
                    replacement: format!("{indent}let {name} = {expression};\n"),
                },
                TextEdit {
                    location,
                    replacement: name,
                },
            ],
        });
    }

    pub(crate) fn memory(
        map: &SourceMap,
        p: &Program,
        e: crate::memory::MemoryError,
        file: &Path,
    ) -> Self {
        use crate::memory::MemoryErrorKind::*;
        let (code, m) = match e.kind {
            RecursiveLayout(t) => (
                E0601,
                format!(
                    "recursive stored type `{}` has no finite compile-time size",
                    typing::type_name(p, t)
                ),
            ),
            RepeatedEscape(_) => (
                E0602,
                "a value from a previous iteration can still occupy this storage".into(),
            ),
            ConflictingDestination(_) => {
                (E0603, "two live values require the same destination".into())
            }
            UnresolvedEscape(_) => (E0603, "the value can outlive its planned storage".into()),
            SuspendedExtraction {
                binding,
                call,
                suspension,
            } => {
                let symbol = p.symbols().symbol(binding).expect("saved local binding");
                let name = &symbol.name;
                let mut d = Self::at(
                    map,
                    e.node,
                    e.span,
                    E0604,
                    format!("`{name}` still needs the temporary result's storage after extraction"),
                    file,
                );
                d.primary.message = if e.node == call {
                    format!("this temporary result contains `{name}`")
                } else {
                    format!("`{name}` is used here after the temporary result has been dropped")
                };
                d.associate(
                    map,
                    p,
                    call,
                    &format!("this call returns a temporary result containing `{name}`"),
                );
                d.associate(
                    map,
                    p,
                    suspension,
                    &format!("the Future needs storage for `{name}` across this suspension"),
                );
                d.notes.push(format!(
                    "`?` extracts `{name}` without moving its bytes. \
                     Naming the result keeps its storage in the Future across suspension."
                ));
                d.suggest_split(map, p, symbol, call);
                return d;
            }
            InvalidConfiguration(s) | IncompatiblePlacement(s) => (
                E0604,
                typing::prose(&s, "incompatible storage requirements").into(),
            ),
            RegionCapacityRequired(_) => (
                E0604,
                "the growing region needs a configured capacity".into(),
            ),
            Overflow => (
                E0604,
                "the storage layout overflows the target address space".into(),
            ),
            MissingLayout(t) => (
                E0604,
                format!("no layout for `{}`", typing::type_name(p, t)),
            ),
            UnsupportedResource(_) => (
                E0604,
                "no storage plan is available for this resource".into(),
            ),
            OwnershipRequired => (
                E0604,
                "storage planning requires successful ownership validation".into(),
            ),
            TargetRequired => (
                E0604,
                "storage planning requires a compilation target".into(),
            ),
            MissingEvidence(_) => (
                E0604,
                "missing storage information for this operation".into(),
            ),
            InvalidLayout => (E0604, "cannot establish a valid storage layout here".into()),
        };
        let mut d = Self::at(map, e.node, e.span, code, m, file);
        if let Some(body) = e.body {
            d.associate(
                map,
                p,
                body.declaration,
                "while planning storage for this body",
            )
        }
        d.help(code.explanation());
        d
    }
    pub(crate) fn constant(
        map: &SourceMap,
        p: &Program,
        e: crate::constant_eval::ConstantError,
        file: &Path,
    ) -> Self {
        use crate::constant_eval::ConstantErrorKind::*;
        let (code, msg) = match &e.kind {
            Overflow(t) => (
                E0702,
                format!("constant overflow for {}", typing::type_name(p, *t)),
            ),
            FalseGuarantee => (E0705, "guarantee is always false".into()),
            NonFinite(t) => (
                E0702,
                format!("non-finite constant for {}", typing::type_name(p, *t)),
            ),
            DivisionByZero => (E0704, "division by zero in a constant expression".into()),
            InvalidShift => (E0704, "invalid shift count in a constant expression".into()),
            Cycle(_) => (E0703, "cyclic constant dependency".into()),
            EvaluationLimit => (E0701, "constant evaluation exceeded its work limit".into()),
            MemoryRequired => (
                E0701,
                "constant evaluation requires a completed memory plan".into(),
            ),
            MissingSaved(_) => (
                E0701,
                "missing type or layout information for this constant".into(),
            ),
            NonConstant => (
                E0701,
                "this expression is not a compile-time constant".into(),
            ),
        };
        let mut d = Self::at(map, e.node_id, e.span, code, msg, file);
        if let Cycle(keys) = e.kind {
            for key in keys {
                if let Some(n) = p.symbols().name_node(key.symbol) {
                    d.associate(map, p, n, "part of this cycle")
                }
            }
        }
        d
    }
    pub(crate) fn backend(
        map: &SourceMap,
        _: &Program,
        e: crate::backend::BackendError,
        file: &Path,
    ) -> Self {
        use crate::backend::BackendErrorKind::*;
        let (code, msg) = match &e.kind {
            EntryRequired => (E0801, "no main function found"),
            InvalidEntry => (E0801, "invalid main function signature"),
            Unsupported(s) => (
                E0802,
                typing::prose(s, "unsupported operation for this backend"),
            ),
            ConstantsRequired => (E0802, "code generation requires evaluated constants"),
            InconsistentEvidence(s) => (
                E0802,
                typing::prose(s, "the backend is missing required compilation information"),
            ),
        };
        let mut d = Self::at(map, e.node, e.span, code, msg, file);
        d.help(code.explanation());
        d
    }
}
