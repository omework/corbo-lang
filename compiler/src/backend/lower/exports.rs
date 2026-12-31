//! Resolve public names and transport types once, while semantic IDs and
//! target layouts are available. Emission only sees the completed interface.
use super::*;
use crate::symbol::SymbolKind;

pub(super) fn collect(
    program: &Program,
    namespace: &str,
) -> Result<Vec<(NodeId, Export)>, (NodeId, String)> {
    if !identifier(namespace) || matches!(namespace, "corbo" | "corbo_generated" | "std") {
        return Err((
            program.root_node(),
            format!("invalid C++ library namespace {namespace:?}"),
        ));
    }
    let symbols = program.symbols();
    let owners = symbols
        .symbols()
        .iter()
        .filter(|s| matches!(s.kind, SymbolKind::Struct | SymbolKind::Enum))
        .filter_map(|s| s.member_scope.map(|scope| (scope, s)))
        .collect::<HashMap<_, _>>();
    let mut entries = Vec::new();
    let mut tags = HashMap::new();
    for sig in program.signatures().functions().filter(|s| s.is_extern) {
        let node = sig.header;
        let symbol = symbols.symbol(sig.symbol).unwrap();
        if symbol.module != program.entry_module()
            || program.is_active(sig.declaration) == Some(false)
        {
            continue;
        }
        let owner = if symbol.kind == SymbolKind::Method {
            let parent = owners.get(&symbol.scope_id).ok_or_else(|| {
                (
                    node,
                    "extern method requires a concrete declaring type".into(),
                )
            })?;
            Some(parent.name.clone())
        } else {
            None
        };
        if !identifier(&symbol.name)
            || owner
                .as_ref()
                .is_some_and(|s| !identifier(s) || s == &symbol.name)
        {
            return Err((
                node,
                "choose an extern name usable as a C++ identifier".into(),
            ));
        }
        let mut transport = |ty| match program.types().get(ty) {
            Some(Type::Builtin(b)) if *b != B::Str => Ok(ExportType::Scalar(*b)),
            Some(Type::Struct { symbol, arguments } | Type::Enum { symbol, arguments })
                if arguments.is_empty() =>
            {
                let name = &symbols.symbol(*symbol).unwrap().name;
                if !identifier(name) || tags.insert(name.clone(), ty).is_some_and(|t| t != ty) {
                    return Err((node, format!("ambiguous or invalid C++ type name {name}")));
                }
                Ok(ExportType::Nominal(name.clone()))
            }
            _ => Err((
                node,
                "no typed native mapping for this extern storage type".into(),
            )),
        };
        let inputs = sig
            .receiver
            .iter()
            .chain(&sig.parameters)
            .map(|p| transport(p.ty.type_id().unwrap()))
            .collect::<Result<Vec<_>, _>>()?;
        let output = match sig.return_type.and_then(|id| program.types().get(id)) {
            None | Some(Type::Unit) => ExportResult::Unit,
            Some(Type::StaticAddress(t)) => ExportResult::Static(transport(*t)?),
            Some(Type::Address(t)) => ExportResult::Address(
                transport(*t)?,
                program
                    .memory()
                    .unwrap()
                    .layouts
                    .get(*t)
                    .ok_or_else(|| (node, "missing extern address target layout".into()))?
                    .layout,
            ),
            _ => return Err((node, "missing extern result contract".into())),
        };
        entries.push((
            sig.declaration,
            Export {
                function: 0,
                name: symbol.name.clone(),
                owner,
                inputs,
                output,
            },
        ));
    }
    if entries.is_empty() {
        return Err((
            program.root_node(),
            "library needs at least one extern pub fn in its entry module".into(),
        ));
    }
    entries.sort_by_key(|(node, _)| *node);
    Ok(entries)
}

// These names are emitted as C++17 identifiers in the public header.
fn identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !name.contains("__")
        && !matches!(
            name,
            "alignas"
                | "alignof"
                | "and"
                | "and_eq"
                | "asm"
                | "auto"
                | "bitand"
                | "bitor"
                | "bool"
                | "break"
                | "case"
                | "catch"
                | "char"
                | "char16_t"
                | "char32_t"
                | "class"
                | "compl"
                | "const"
                | "constexpr"
                | "const_cast"
                | "continue"
                | "decltype"
                | "default"
                | "delete"
                | "do"
                | "double"
                | "dynamic_cast"
                | "else"
                | "enum"
                | "explicit"
                | "export"
                | "extern"
                | "false"
                | "float"
                | "for"
                | "friend"
                | "goto"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "mutable"
                | "namespace"
                | "new"
                | "noexcept"
                | "not"
                | "not_eq"
                | "nullptr"
                | "operator"
                | "or"
                | "or_eq"
                | "private"
                | "protected"
                | "public"
                | "register"
                | "reinterpret_cast"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "static_assert"
                | "static_cast"
                | "struct"
                | "switch"
                | "template"
                | "this"
                | "thread_local"
                | "throw"
                | "true"
                | "try"
                | "typedef"
                | "typeid"
                | "typename"
                | "union"
                | "unsigned"
                | "using"
                | "virtual"
                | "void"
                | "volatile"
                | "wchar_t"
                | "while"
                | "xor"
                | "xor_eq"
        )
}
