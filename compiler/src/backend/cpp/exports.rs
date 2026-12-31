//! The same declaration formatter drives the installed header and definitions.
//! The existing invoke adapter accepts bounded inputs, including foreign homes.
use super::*;
use ast::BuiltinTypeKind as B;
use std::collections::{BTreeMap, BTreeSet};

fn spelling(ty: &ExportType) -> &str {
    match ty {
        ExportType::Nominal(n) => n,
        ExportType::Scalar(k) => match k {
            B::U8 => "uint8_t",
            B::U16 => "uint16_t",
            B::U32 => "uint32_t",
            B::U64 => "uint64_t",
            B::I8 => "int8_t",
            B::I16 => "int16_t",
            B::I32 => "int32_t",
            B::I64 => "int64_t",
            B::Usize => "uintptr_t",
            B::Isize => "intptr_t",
            B::Bool => "bool",
            B::Char => "char32_t",
            B::F32 => "float",
            B::F64 => "double",
            B::Str => unreachable!(),
        },
    }
}

fn declaration(e: &Export, definition: bool) -> String {
    let output = match &e.output {
        ExportResult::Unit => "void".to_string(),
        ExportResult::Static(t) => format!("::corbo::StaticAddress<{}>", spelling(t)),
        ExportResult::Address(t, _) => format!("::corbo::Address<{}>", spelling(t)),
    };
    let args = e
        .inputs
        .iter()
        .enumerate()
        .map(|(i, t)| format!("const ::corbo::StaticAddress<{}>& key{i}", spelling(t)))
        .collect::<Vec<_>>()
        .join(", ");
    let owner = e
        .owner
        .as_ref()
        .filter(|_| definition)
        .map(|s| format!("{s}::"))
        .unwrap_or_default();
    format!("{output} {owner}{}({args}) noexcept", e.name)
}

fn declarations(library: &Library) -> String {
    let mut out = format!("namespace {} {{\n", library.namespace);
    let mut tags = BTreeSet::new();
    let mut methods = BTreeMap::<_, Vec<_>>::new();
    for e in &library.exports {
        if let Some(owner) = &e.owner {
            tags.insert(owner);
            methods.entry(owner).or_default().push(e);
        }
        let result = match &e.output {
            ExportResult::Unit => None,
            ExportResult::Static(t) | ExportResult::Address(t, _) => Some(t),
        };
        for t in e.inputs.iter().chain(result) {
            if let ExportType::Nominal(name) = t {
                tags.insert(name);
            }
        }
    }
    for tag in tags {
        writeln!(out, "struct {tag};").unwrap();
    }
    for (owner, items) in methods {
        writeln!(out, "struct {owner} final {{\n  {owner}() = delete;").unwrap();
        for e in items {
            writeln!(out, "  static {};", declaration(e, false)).unwrap();
        }
        out.push_str("};\n");
    }
    for e in library.exports.iter().filter(|e| e.owner.is_none()) {
        writeln!(out, "{};", declaration(e, false)).unwrap();
    }
    out.push_str("}\n");
    out
}

pub(in crate::backend) fn header(library: &Library) -> String {
    format!(
        "#pragma once\n#include <corbo/boot.hpp>\nstatic_assert(CORBO_RUNTIME_ABI_VERSION == 5, \"incompatible Corbo runtime ABI\");\n{}",
        declarations(library)
    )
}

pub(super) fn emit(out: &mut String, info: &BackendInfo, library: &Library) {
    out.push_str("} // namespace corbo_generated\n");
    out.push_str(&declarations(library));
    writeln!(out, "namespace {} {{", library.namespace).unwrap();
    for e in &library.exports {
        let f = &info.functions[e.function];
        writeln!(out, "{} {{", declaration(e, true)).unwrap();
        out.push_str("  using namespace ::corbo_generated;\n  auto* stack=::corbo::runtime.stack();\n  ::corbo::detail::Workspace entry(stack,region_default);\n");
        writeln!(out, "  Ref args[{}]{{}};", e.inputs.len().max(1)).unwrap();
        for i in 0..e.inputs.len() {
            writeln!(out,"  const auto b{i}=::corbo::resolve(key{i});\n  if(!b{i}.stack) fail(\"expired extern input {i}\");\n  args[{i}]=binding_ref(b{i});").unwrap();
        }
        writeln!(
            out,
            "  Ref result; reserve(stack,result,{}ULL,{}ULL,0);",
            f.return_layout.size, f.return_layout.align
        )
        .unwrap();
        reserve_attached(out, f);
        let attached = if f.requirements.is_empty() {
            "nullptr"
        } else {
            "attached"
        };
        writeln!(out,"  uint64_t pc=0;\n  [[maybe_unused]] Ref returned=invoke{}(stack,result,Ref{{}},args,{attached},0,pc);",e.function).unwrap();
        match &e.output {
            ExportResult::Unit => (),
            ExportResult::Static(t) => {
                writeln!(out,"  const auto key=static_key(stack,returned);\n  const auto value=::corbo::StaticAddress<{}>::load(&key);",spelling(t)).unwrap();
            }
            ExportResult::Address(t, layout) => {
                writeln!(out,"  const Ref source=component(stack,returned,Cell{{0,0,{}ULL,{}ULL}});\n  const ::corbo::Address<{}> value({{source.home,source.address}});",layout.size,layout.align,spelling(t)).unwrap();
            }
        }
        release_call(out, f);
        if !matches!(e.output, ExportResult::Unit) {
            out.push_str("  return value;\n");
        }
        out.push_str("}\n");
    }
    out.push_str("}\n");
}
