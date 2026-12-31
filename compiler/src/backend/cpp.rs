use super::*;
use crate::ast::{BinaryOperatorKind as B, UnaryOperatorKind as U};
use std::{collections::HashMap, fmt::Write};
mod exports;
mod native;
pub(super) use exports::header;

fn kind(k: ValueKind) -> String {
    match k {
        ValueKind::Unit => "K{0,0}".into(),
        ValueKind::Integer { signed, bits } => {
            format!("K{{{bits},{}}}", if signed { 1 } else { 0 })
        }
        ValueKind::F32 => "K{32,2}".into(),
        ValueKind::F64 => "K{64,2}".into(),
        ValueKind::Bool => "K{8,3}".into(),
        ValueKind::Char => "K{32,0}".into(),
        ValueKind::DirectCallable | ValueKind::NativeAddress => "K{64,0}".into(),
        ValueKind::Aggregate => "K{0,5}".into(),
    }
}
fn unary(op: U) -> &'static str {
    match op {
        U::Negate => "neg",
        U::BitwiseNot => "inv",
        U::LogicalNot => "not_",
    }
}
fn binary(op: B) -> &'static str {
    match op {
        B::Add => "add",
        B::Subtract => "sub",
        B::Multiply => "mul",
        B::Divide => "div",
        B::Remainder => "rem",
        B::ShiftLeft => "shl",
        B::ShiftRight => "shr",
        B::BitwiseAnd => "and_",
        B::BitwiseOr => "or_",
        B::BitwiseXor => "xor_",
        B::Equal => "eq",
        B::NotEqual => "ne",
        B::LessThan => "lt",
        B::LessOrEqual => "le",
        B::GreaterThan => "gt",
        B::GreaterOrEqual => "ge",
        B::LogicalAnd | B::LogicalOr => "logical",
    }
}
/// Tables are built once from finalized IR. Numbering and emission order
/// always come from the original vectors, including deferred continuations.
#[derive(Default)]
struct EmissionIndex {
    resources: HashMap<usize, usize>,
    parameters: HashMap<SlotId, usize>,
    resumes: HashMap<(usize, usize), (usize, bool)>,
}
impl EmissionIndex {
    fn new(f: &Function) -> Self {
        let mut map = Self::default();
        for (i, resource) in f.resources.iter().enumerate() {
            map.resources.entry(resource.id).or_insert(i);
        }
        for (i, &parameter) in f.parameters.iter().enumerate() {
            map.parameters.entry(parameter).or_insert(i);
        }
        if f.deferred.is_some() {
            for (bi, block) in f.blocks.iter().enumerate() {
                for (ii, inst) in block.instructions.iter().enumerate() {
                    let after = match inst.instruction {
                        Instruction::Checkpoint { yielding: true, .. } => true,
                        Instruction::AwaitDeferred { suspend: true, .. } => false,
                        _ => continue,
                    };
                    map.resumes.insert((bi, ii), (map.resumes.len() + 1, after));
                }
            }
        }
        map
    }
}

pub(super) fn emit(info: &BackendInfo) -> String {
    let indices = info
        .functions
        .iter()
        .map(EmissionIndex::new)
        .collect::<Vec<_>>();
    let mut out = String::from(
        "// Generated Corbo synchronous value module. Compiler ABI; native metadata is separate.\n",
    );
    let os = match info.target.os {
        crate::program::OperatingSystem::Macos => "defined(__APPLE__)",
        crate::program::OperatingSystem::Linux => "defined(__linux__)",
        crate::program::OperatingSystem::Windows => "defined(_WIN64)",
    };
    let arch = match info.target.arch {
        crate::program::Architecture::Aarch64 => "defined(__aarch64__)",
        crate::program::Architecture::X86_64 => "defined(__x86_64__)",
    };
    writeln!(out,"#if !({os}) || !({arch})\n#error Generated module target does not match the C++ toolchain\n#endif").unwrap();
    out.push_str(include_str!("../../../stdlib/native/compiler-support.hpp"));
    let mut native_headers = std::collections::BTreeSet::new();
    for function in &info.functions {
        for block in &function.blocks {
            for i in &block.instructions {
                if let Instruction::NativeCpp { includes, .. } = &i.instruction {
                    native_headers.extend(includes);
                }
            }
        }
    }
    out.push_str("\n#include <corbo/boot.hpp>\n");
    if uses_runtime(info) {
        out.push_str("#include <corbo/vector.hpp>\n");
    }
    for header in native_headers {
        writeln!(out, "\n#include \"{header}\"").unwrap();
    }
    out.push_str("\nnamespace corbo_generated {\n");
    emit_deferred_declarations(&mut out, info);
    for (i, f) in info.functions.iter().enumerate() {
        signature(&mut out, i, f, true);
        out.push_str(";\n");
    }
    for finalizer in &info.finalizers {
        writeln!(
            out,
            "[[maybe_unused]] static void finalize_{}(CorboStack*,Ref,uint64_t=0) noexcept;",
            finalizer.id
        )
        .unwrap();
    }
    for i in 0..info.functions.len() {
        writeln!(out,"[[maybe_unused]] static Ref invoke{i}(CorboStack*,Ref,Ref,Ref*,const Ref*,uint64_t,uint64_t&) noexcept;").unwrap();
    }
    for (fi, f) in info.functions.iter().enumerate() {
        signature(&mut out, fi, f, false);
        out.push_str(" {\n  (void)stack;(void)result;(void)allocation_context;\n");
        if f.blocks
            .iter()
            .any(|b| matches!(b.terminator, Terminator::Resume(_)))
        {
            out.push_str("  uint64_t child_pc=0;\n");
        }
        if f.deferred.is_some() {
            writeln!(out,"  auto* state=static_cast<DeferredState{fi}*>(control);Ref frame=control->frame;Ref* v=state->v;Ref* resource=state->resource;(void)frame;(void)v;(void)resource;").unwrap();
        } else {
            writeln!(
                out,
                "  Ref v[{}]{{}};Ref resource[{}]{{}};(void)v;(void)resource;",
                f.slots.max(1),
                f.resource_slots.max(1)
            )
            .unwrap();
        }
        if f.deferred.is_some() {
            out.push_str("  if(control->pc==0){\n");
        }
        for id in &f.prologue {
            let r = &f.resources[indices[fi].resources[id]];
            writeln!(
                out,
                "  {}(stack,resource[{id}],{}ULL,{}ULL,{}ULL);",
                if r.independent {
                    "reserve_static"
                } else {
                    "reserve"
                },
                r.layout.size,
                r.layout.align,
                r.tail
            )
            .unwrap();
        }
        if f.deferred.is_some() {
            out.push_str("  }\n");
        }
        for a in &f.access.acquisitions {
            writeln!(
                out,
                "  a{}.data=a{}.immediate ? nullptr : p{};",
                a.slot.0, a.slot.0, a.slot.0
            )
            .unwrap();
        }
        let mut registers = std::collections::BTreeSet::new();
        for b in &f.blocks {
            for i in &b.instructions {
                if let Instruction::Snapshot { register, .. } = i.instruction {
                    registers.insert(register);
                }
            }
        }
        for n in registers {
            writeln!(
                out,
                "  uint64_t r{}[2]{{}}; (void)r{};",
                n.index(),
                n.index()
            )
            .unwrap();
        }
        if f.deferred.is_some() {
            out.push_str("  if(control->pc==0){\n");
        }
        for p in &f.parameters {
            writeln!(out, "  v[{}]=a{};", p.0, p.0).unwrap();
        }
        if f.deferred.is_some() {
            out.push_str("  }\n");
        }

        // Result storage is supplied before entering the callee's body. It is
        // never released by the callee; aliases to input bypass it entirely.
        for bi in 0..f.blocks.len() {
            writeln!(out, "  if (false) goto b{bi};").unwrap();
        }
        let resumes = &indices[fi].resumes;
        if f.deferred.is_some() {
            out.push_str("  switch(control->pc){\n");
            for id in 1..=resumes.len() {
                writeln!(out, "  case {id}:goto resume{id};").unwrap();
            }
            out.push_str("  case 0:break;default:fail(\"invalid deferred continuation\");}\n");
        }
        writeln!(out, "  goto b{};", f.entry.0).unwrap();
        for (bi, b) in f.blocks.iter().enumerate() {
            // Every block label is referenced even if upstream proved it dead;
            // this keeps strict warning builds independent of graph reachability.
            writeln!(out, "b{bi}:\n  ;").unwrap();
            for (ii, i) in b.instructions.iter().enumerate() {
                if let Some((id, false)) = resumes.get(&(bi, ii)) {
                    writeln!(out, "resume{id}:;control->pc={id};").unwrap();
                }
                writeln!(
                    out,
                    "  // node {} at {}:{}",
                    i.node.index(),
                    i.span.line,
                    i.span.column
                )
                .unwrap();
                emit_instruction(
                    &mut out,
                    info,
                    &indices,
                    fi,
                    &i.instruction,
                    ii + 1 == b.instructions.len() && matches!(b.terminator, Terminator::Resume(_)),
                );
                if let Some((id, true)) = resumes.get(&(bi, ii)) {
                    writeln!(out,"  control->pc={id};control->status=control->next_yield;control->next_yield=CORBO_YIELD;return Ref{{}};\nresume{id}:;").unwrap();
                }
            }
            if let Some(exit) = f.exits.get(&BlockId(bi)) {
                if f.deferred.is_some() {
                    writeln!(
                        out,
                        "  control->status=CORBO_READY;control->pc=UINT64_MAX-{exit}ULL;"
                    )
                    .unwrap();
                } else {
                    writeln!(out, "  return_pc=UINT64_MAX-{exit}ULL;").unwrap();
                }
            }
            match &b.terminator {
                Terminator::StringEqual {
                    source,
                    bytes,
                    yes,
                    no,
                } => {
                    out.push_str("  {\n");
                    emit_bytes(&mut out, "pattern_bytes", bytes);
                    writeln!(out,"  if(string_equal(stack,{},pattern_bytes,{}ULL))goto b{};else goto b{};\n  }}",place(source),bytes.len(),yes.0,no.0).unwrap();
                }
                Terminator::Jump(to) => {
                    writeln!(out, "  goto b{};", to.0).unwrap();
                }
                Terminator::Branch { source, yes, no } => {
                    writeln!(
                        out,
                        "  if(load(stack,{},K{{8,3}})) goto b{}; else goto b{};",
                        place(&source),
                        yes.0,
                        no.0
                    )
                    .unwrap();
                }
                Terminator::Return(slot) => {
                    writeln!(
                        out,
                        "  return {};",
                        slot.map(|s| format!("v[{}]", s.0))
                            .unwrap_or("constant(0)".into())
                    )
                    .unwrap();
                }
                Terminator::ReturnScalar { value, kind: scalar, layout } => {
                    // This is the saved owned/constant operand discriminator,
                    // not a copy of an ordinary acquired scalar parameter.
                    writeln!(out, "  if(v[{}].immediate){{Ref owned=view(stack,result,0ULL,{}ULL,{}ULL);store(stack,owned,{},v[{}].bits);v[{}]=owned;}}", value.0, layout.size, layout.align, kind(*scalar), value.0, value.0).unwrap();
                    writeln!(out, "  return v[{}];", value.0).unwrap();
                }
                Terminator::Variant {
                    source,
                    discriminant,
                    yes,
                    no,
                } => {
                    writeln!(out, "  if(load(stack,view(stack,{},{}ULL,4,4),K{{32,0}})=={}ULL) goto b{}; else goto b{};",
                        place(source), discriminant.offset, discriminant.value, yes.0, no.0).unwrap();
                }
                Terminator::Equal {
                    source,
                    kind: k,
                    bits,
                    yes,
                    no,
                } => {
                    writeln!(out, "  if(binary(Op::eq,{},{},load(stack,{},{}),{}ULL)) goto b{}; else goto b{};",
                        kind(*k), kind(*k), place(source), kind(*k), bits, yes.0, no.0).unwrap();
                }
                Terminator::SelectBinding { branches, fallback } => {
                    for (tests, target) in branches {
                        let condition = tests
                            .iter()
                            .map(binding_test)
                            .collect::<Vec<_>>()
                            .join(" && ");
                        writeln!(out, "  if({condition}) goto b{};", target.0).unwrap();
                    }
                    writeln!(out, "  goto b{};", fallback.0).unwrap();
                }
                Terminator::Resume(targets) => {
                    for (i, target) in targets.iter().enumerate().skip(1) {
                        writeln!(out, "  if(child_pc==UINT64_MAX-{i}ULL) goto b{};", target.0)
                            .unwrap();
                    }
                    writeln!(out, "  goto b{};", targets[0].0).unwrap();
                }
                Terminator::GuaranteeFailed(span) => {
                    writeln!(
                        out,
                        "  fail(\"guarantee failed at {}:{}\");",
                        span.line, span.column
                    )
                    .unwrap();
                }
                Terminator::Unreachable => out.push_str("  fail(\"unreachable control flow\");\n"),
            }
        }
        // Avoid unused-label warnings for blocks eliminated by constant control flow.
        out.push_str("}\n");
    }
    emit_finalizers(&mut out, info);
    emit_deferred_callbacks(&mut out, info, &indices);
    for (i, function) in info.functions.iter().enumerate() {
        if let Some(deferred) = &function.deferred {
            writeln!(out,"[[maybe_unused]] static Ref invoke{i}(CorboStack* stack,Ref result,Ref descriptor,Ref* args,const Ref* attached,uint64_t allocation_context,[[maybe_unused]] uint64_t& pc) noexcept {{(void)descriptor;(void)args;").unwrap();
            for (index, field) in deferred.captures.iter().enumerate() {
                let source = if function.descriptor == function.parameters.get(index).copied() {
                    "descriptor".to_owned()
                } else {
                    format!("args[{index}]")
                };
                writeln!(
                    out,
                    "bind_cell(stack,result,{},{});",
                    cell_layout(field),
                    source
                )
                .unwrap();
            }
            writeln!(out,"create_deferred{i}(stack,result,{},attached,allocation_context,{});return result;}}",if function.return_kind==ValueKind::Unit{"Ref{}".into()}else{format!("component(stack,result,Cell{{0,8,{}ULL,{}ULL}})",function.return_layout.size,function.return_layout.align)},deferred.is_send).unwrap();
            continue;
        }
        writeln!(out,"[[maybe_unused]] static Ref invoke{i}(CorboStack* stack,Ref result,Ref descriptor,Ref* args,const Ref* attached,uint64_t allocation_context,[[maybe_unused]] uint64_t& pc) noexcept {{ (void)descriptor;(void)args;(void)attached;return f{i}(stack,result").unwrap();
        for (index, slot) in function.parameters.iter().enumerate() {
            write!(
                out,
                ",{}",
                if function.descriptor == Some(*slot) {
                    "descriptor".to_owned()
                } else {
                    format!("args[{index}]")
                }
            )
            .unwrap();
        }
        for a in &function.access.acquisitions {
            let index = indices[i].parameters[&a.slot];
            write!(
                out,
                ",argument_payload({})",
                if function.descriptor == Some(a.slot) {
                    "descriptor".to_owned()
                } else {
                    format!("args[{index}]")
                }
            )
            .unwrap();
        }
        if !function.requirements.is_empty() {
            out.push_str(",attached");
        }
        out.push_str(",allocation_context");
        if !function.exits.is_empty() {
            out.push_str(",pc");
        }
        out.push_str(");}\n");
    }
    if let Some(library) = &info.library {
        exports::emit(&mut out, info, library);
        return out;
    }
    let f = &info.functions[info.entry];
    writeln!(
        out,
        r#"}} // namespace corbo_generated
extern "C" uint64_t corbo_entry(CorboStack* stack) noexcept {{
  using namespace corbo_generated;
  ::corbo::detail::Workspace entry(stack, region_default);
  Ref result; reserve(stack,result,{}ULL,{}ULL,0);"#,
        f.return_layout.size, f.return_layout.align
    )
    .unwrap();
    reserve_attached(&mut out, f);
    writeln!(
        out,
        "  Ref returned=f{}(stack,result{});\n  uint64_t bits=load(stack,returned,{});",
        info.entry,
        if f.requirements.is_empty() {
            ""
        } else {
            ",attached"
        },
        kind(f.return_kind)
    )
    .unwrap();
    release_call(&mut out, f);
    out.push_str(
        r#"  return bits;
}
#ifndef CORBO_NO_MAIN
int main(int argc, char** argv) noexcept {
  corbo_generated::process_argc=argc;
  corbo_generated::process_argv=argv;
  corbo::runtime.boot(corbo_generated::runtime_config, corbo_generated::region_default);
  uint64_t result=corbo_entry(corbo::runtime.stack());
  // A standalone program terminates with main. Only an embedded host drains
  // outstanding work instead of terminating the process.
  auto* executor=corbo::runtime.current().context.execution;
  if(executor && corbo_runtime_pending(executor)) {
    std::fflush(nullptr);
    std::_Exit(static_cast<int>(result & 255ULL));
  }
  corbo::runtime.shutdown();
  return static_cast<int>(result & 255ULL);
}
#endif
"#,
    );
    out
}

// Parameter roots are ordinary acquisitions already proved valid and independent.
// Result capabilities can be absent or uninitialized and receive no such promise.
fn signature(out: &mut String, index: usize, f: &Function, declaration: bool) {
    if !f.access.acquisitions.is_empty() {
        let indices = (0..f.access.acquisitions.len())
            .map(|i| (3 + f.parameters.len() + i).to_string())
            .collect::<Vec<_>>()
            .join(",");
        writeln!(out, "[[gnu::nonnull({indices})]]").unwrap();
    }
    write!(out, "static Ref f{index}(CorboStack* stack, Ref result").unwrap();
    for p in &f.parameters {
        write!(out, ", Ref a{}", p.0).unwrap();
    }
    for a in &f.access.acquisitions {
        write!(out, ", unsigned char* __restrict__ p{}", a.slot.0).unwrap();
    }
    if !f.requirements.is_empty() {
        out.push_str(", const Ref* attached");
    }
    out.push_str(", uint64_t allocation_context");
    if !f.exits.is_empty() && f.deferred.is_none() {
        out.push_str(", uint64_t& return_pc");
    } else if declaration && f.deferred.is_none() {
        out.push_str("=0");
    }
    if f.deferred.is_some() {
        out.push_str(",DeferredControl* control");
    }
    out.push_str(") noexcept");
}

fn allocation(f: &Function, site: SiteId) -> String {
    let a = &f.allocations[site.0];
    let view = |base: String, offset: u64| {
        format!(
            "view(stack,{base},{offset}ULL,{}ULL,{}ULL)",
            a.layout.size, a.layout.align
        )
    };
    match a.storage {
        Storage::StateFrame { offset } => view("frame".into(), offset),
        Storage::Unit => "constant(0)".into(),
        Storage::Resource(id) => format!("resource[{id}]"),
        Storage::EvidenceOnly => panic!("foreign proof site cannot be executed"),
        Storage::PreparedComponent => {
            panic!("prepared sequence component is supplied at initialization")
        }
        Storage::Result { offset } => view("result".into(), offset),
        Storage::Inline { container, offset } => view(allocation(f, container), offset),
        Storage::Attached {
            requirement,
            offset,
        } => view(format!("attached[{requirement}]"), offset),
    }
}
fn cell_layout(field: &ComponentLayout) -> String {
    format!(
        "Cell{{{}ULL,{}ULL,{}ULL,{}ULL}}",
        if field.inline {
            field.ty.index() + 1
        } else {
            0
        },
        field.offset,
        field.layout.size,
        field.layout.align
    )
}
fn component_parent(parent: &str, field: &ComponentLayout) -> String {
    if let Some(sequence) = &field.sequence {
        format!(
            "sequence_cell(stack,{parent},{}ULL,{}ULL,{}ULL)",
            sequence.index, sequence.stride, sequence.alignment
        )
    } else {
        parent.to_owned()
    }
}
fn component_value(parent: &str, field: &ComponentLayout) -> String {
    let parent = component_parent(parent, field);
    if field.sequence.as_ref().is_some_and(|s| s.raw) {
        parent
    } else {
        format!("component(stack,{parent},{})", cell_layout(field))
    }
}
fn place(p: &Place) -> String {
    let mut s = format!("v[{}]", p.slot.0);
    for field in &p.fields {
        s = component_value(&s, field);
    }
    s
}
fn bind(out: &mut String, target: &Place, source: &str) {
    if target.fields.is_empty() {
        writeln!(out, "  v[{}]={source};", target.slot.0).unwrap();
    } else {
        let mut parent = target.clone();
        let field = parent.fields.pop().unwrap();
        writeln!(
            out,
            "  bind_cell(stack,{},{},{source});",
            component_parent(&place(&parent), &field),
            cell_layout(&field)
        )
        .unwrap();
    }
}

fn location(p: &Location) -> String {
    let base = match &p.base {
        LocationBase::ItemRegion { slot, size, tail } => {
            let bytes = match size {
                CallbackSize::Fixed(n) => format!("{n}ULL"),
                CallbackSize::CallerCapacity { fallback } => format!(
                    "callback_capacity(allocation_context,{}ULL)",
                    fallback.unwrap_or(0)
                ),
            };
            format!(
                "reserve_item_region(v[{}],{bytes},{}ULL,{tail}ULL)",
                slot.0, p.alignment
            )
        }
        LocationBase::Prepared(slot) => format!("v[{}]", slot.0),
        LocationBase::Resource(i) => format!("resource[{i}]"),
        LocationBase::Input(s) => format!("a{}", s.0),
        LocationBase::Result => "result".into(),
        LocationBase::StateFrame => "frame".into(),
        LocationBase::Attached(i) => format!("attached[{i}]"),
        LocationBase::Component(parent, c) => component_value(&location(parent), c),
    };
    match p.extent {
        Extent::Fixed(size) => format!(
            "view(stack,{base},{}ULL,{size}ULL,{}ULL)",
            p.offset, p.alignment
        ),
        Extent::Bound => format!(
            "remaining_view(stack,{base},{}ULL,{}ULL)",
            p.offset, p.alignment
        ),
    }
}

fn allocation_context(context: &AllocationContext) -> String {
    if let Some(size) = context.block {
        format!("{size}ULL")
    } else if let Some(size) = context.global {
        format!("(allocation_context?allocation_context:{size}ULL)")
    } else {
        "allocation_context".into()
    }
}
fn tag_check(p: &Place, tag: &Discriminant) -> String {
    format!(
        "load(stack,view(stack,{},{}ULL,4,4),K{{32,0}})=={}ULL",
        place(p),
        tag.offset,
        tag.value
    )
}
fn binding_test(test: &BindingTest) -> String {
    let mut cases = Vec::new();
    for result in &test.result {
        for source in &test.sources {
            let mut terms = vec![format!("v[{}].data", source.place.slot.0)];
            terms.extend(
                result
                    .guards
                    .iter()
                    .chain(&source.guards)
                    .map(|(p, d)| tag_check(p, d)),
            );
            terms.push(format!(
                "same_binding({},{})",
                place(&result.place),
                place(&source.place)
            ));
            cases.push(format!("({})", terms.join(" && ")));
        }
    }
    format!("({})", cases.join(" || "))
}
/// Cleanup is unconditional at this program point except for actual enum tags.
fn begin_cleanup(out: &mut String, guards: &[(Place, Discriminant)]) {
    if guards.is_empty() {
        out.push_str("  {\n");
    } else {
        let condition = guards
            .iter()
            .map(|(p, d)| tag_check(p, d))
            .collect::<Vec<_>>()
            .join(" && ");
        writeln!(out, "  if({condition}) {{").unwrap();
    }
}

fn emit_bytes(out: &mut String, name: &str, bytes: &[u8]) {
    let content = if bytes.is_empty() {
        "0".to_owned()
    } else {
        bytes
            .iter()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    writeln!(
        out,
        "  static const unsigned char {name}[]={{ {content} }};"
    )
    .unwrap();
}

fn emit_finalizers(out: &mut String, info: &BackendInfo) {
    for finalizer in &info.finalizers {
        writeln!(out,"[[maybe_unused]] static void finalize_{}(CorboStack* stack,Ref value,uint64_t region_capacity) noexcept {{ (void)stack;(void)region_capacity;(void)value;",finalizer.id).unwrap();
        if finalizer.deferred {
            out.push_str("  drop_deferred(stack,value);\n}\n");
            continue;
        }
        if let Some(cleanup) = &finalizer.cleanup {
            if !cleanup.attachments.is_empty() {
                writeln!(out, "  Ref attached[{}]{{}};", cleanup.attachments.len()).unwrap();
                for r in &cleanup.attachments {
                    writeln!(
                        out,
                        "  reserve(stack,attached[{}],{},{}ULL,{}ULL);",
                        r.id,
                        match r.size {
                            CallbackSize::Fixed(n) => format!("{n}ULL"),
                            CallbackSize::CallerCapacity { fallback } => format!(
                                "callback_capacity(region_capacity,{}ULL)",
                                fallback.unwrap_or(0)
                            ),
                        },
                        r.alignment,
                        r.tail
                    )
                    .unwrap();
                }
            }
            write!(
                out,
                "  (void)f{}(stack,Ref{{}},value,argument_payload(value)",
                cleanup.function
            )
            .unwrap();
            if !cleanup.attachments.is_empty() {
                out.push_str(",attached");
            }
            out.push_str(",region_capacity);\n");
        }
        for ((field, guard), child) in finalizer.fields.iter().zip(&finalizer.children) {
            if let Some(d) = guard {
                write!(
                    out,
                    "  if(load(stack,view(stack,value,{}ULL,4,4),K{{32,0}})=={}ULL)",
                    d.offset, d.value
                )
                .unwrap();
            }
            writeln!(
                out,
                "  finalize_{}(stack,component(stack,value,{}),region_capacity);",
                child,
                cell_layout(field)
            )
            .unwrap();
        }
        if let Some(sequence) = &finalizer.sequence {
            writeln!(out,"  auto count=load(stack,view(stack,value,8,8,8),K{{64,0}});if(count){{if(count>UINT64_MAX/{}ULL)fail(\"sequence extent overflow\");auto data=backing(stack,value,count*{}ULL,{}ULL);for(auto i=count;i>0;--i){{",sequence.stride,sequence.stride,sequence.alignment).unwrap();
            if let Some(cell) = &sequence.cell {
                writeln!(out,"  auto item=component(stack,view(stack,data,(i-1)*{}ULL,{}ULL,{}ULL),{});finalize_{}(stack,item,region_capacity);",sequence.stride,sequence.stride,sequence.alignment,cell_layout(cell),sequence.element.index()).unwrap();
            } else {
                writeln!(
                    out,
                    "  finalize_{}(stack,view(stack,data,(i-1)*{}ULL,{}ULL,{}ULL),region_capacity);",
                    sequence.element.index(),
                    sequence.stride,
                    sequence.stride,
                    sequence.alignment
                )
                .unwrap();
            }
            out.push_str("  }}\n");
        }
        if let Some(cleanup) = &finalizer.cleanup {
            for r in cleanup.attachments.iter().rev() {
                writeln!(out, "  release(stack,attached[{}]);", r.id).unwrap();
            }
        }
        out.push_str("}\n");
    }
}

fn emit_instruction(
    mut out: &mut String,
    info: &BackendInfo,
    indices: &[EmissionIndex],
    fi: usize,
    instruction: &Instruction,
    resume: bool,
) {
    let f = &info.functions[fi];
    match instruction {
        Instruction::StaticDestination {
            prepared,
            layout,
            scalar,
        } => {
            writeln!(
                out,
                "  reserve_static(stack,v[{}],{}ULL,{}ULL,0);",
                prepared.0, layout.size, layout.align
            )
            .unwrap();
            if let Some((source, k)) = scalar {
                writeln!(
                    out,
                    "  store(stack,v[{}],{},load(stack,{},{}));",
                    prepared.0,
                    kind(*k),
                    place(source),
                    kind(*k)
                )
                .unwrap();
            }
        }
        Instruction::PublishStatic {
            descriptor,
            prepared,
            element,
            region_capacity,
        } => {
            let cleanup = if info.finalizers.iter().any(|f| f.ty == *element) {
                format!(
                    "+[](CorboBinding b,uint64_t cap) noexcept {{ finalize_{}(b.stack,binding_ref(b),cap); }}",
                    element.index()
                )
            } else {
                "nullptr".to_string()
            };
            writeln!(out,"  {{auto item=v[{}];const auto key=corbo_static_publish({{item.home,item.address}},{},{});store_static_key(stack,{},key);}}",prepared.0,cleanup,allocation_context(region_capacity),place(descriptor)).unwrap();
        }
        Instruction::ResolveStatic {
            descriptor,
            prepared,
            target,
            site,
        } => {
            writeln!(out,"  {{const auto hit=corbo_static_resolve(static_key(stack,{}));v[{}]={};store(stack,v[{}],K{{8,0}},hit.stack!=nullptr);if(hit.stack)v[{}]=binding_ref(hit);}}",place(descriptor),target.0,allocation(f,*site),target.0,prepared.0).unwrap();
        }
        Instruction::TransferStaticKey {
            descriptor,
            destination,
        } => {
            writeln!(
                out,
                "  store_static_key(stack,{},static_key(stack,{}));",
                place(destination),
                place(descriptor)
            )
            .unwrap();
        }
        Instruction::FreeStatic { descriptor } => {
            writeln!(
                out,
                "  corbo_static_free(static_key(stack,{}));",
                place(descriptor)
            )
            .unwrap();
        }
        Instruction::PublishStorage {
            sequence,
            stride,
            prepared,
        } => {
            writeln!(out,r#"  {{Ref descriptor={};Ref cell=v[{}];auto count=sequence_query(stack,descriptor,{stride}ULL,false);commit_backing(stack,descriptor,{{cell.home,cell.address}},count+1,{stride}ULL);}}"#,place(sequence),prepared.0).unwrap();
        }
        Instruction::StorageDestination {
            sequence,
            offset,
            stride,
            alignment,
            initializer,
        } => {
            writeln!(out,"  {{Ref descriptor={};auto count=sequence_query(stack,descriptor,{stride}ULL,false);auto offset=load(stack,{},K{{64,0}});",place(sequence),place(offset)).unwrap();
            writeln!(out,r#"  if(count>=UINT64_MAX/{stride}ULL || offset!=count*{stride}ULL)fail("invalid storage offset");auto prepared=corbo_position_prepare(descriptor.home?descriptor.home:stack,descriptor.address,0,{stride}ULL,{alignment}ULL);"#).unwrap();
            match initializer {
                StorageInitializer::Scalar(source, k) => {
                    writeln!(out,"  store(stack,binding_ref(prepared),{},load(stack,{},{}));commit_backing(stack,descriptor,prepared,count+1,{stride}ULL);",kind(*k),place(source),kind(*k)).unwrap();
                }
                StorageInitializer::Constructor(saved) => {
                    writeln!(out, "  v[{}]=binding_ref(prepared);", saved.0).unwrap();
                }
            }
            out.push_str("  }\n");
        }
        Instruction::SequenceQuery {
            fixed_length,
            source,
            kind: query,
            target,
            site,
            stride,
            alignment,
            region_capacity,
        } => {
            if let crate::types::SequenceQueryKind::DropLast(element) = query {
                let destroy = if info.finalizers.iter().any(|f| f.ty == *element) {
                    format!(
                        "auto last=sequence_cell(stack,descriptor,index,{stride}ULL,{alignment}ULL);finalize_{}(stack,last,{});",
                        element.index(),
                        allocation_context(region_capacity)
                    )
                } else {
                    String::new()
                };
                writeln!(
                    out,
                    "  {{Ref descriptor={};sequence(stack,descriptor).drop_last({stride}ULL,[&]([[maybe_unused]] uint64_t index) noexcept {{{destroy}}});}}",
                    place(source)
                )
                .unwrap();
            }
            if let Some(length) = fixed_length {
                writeln!(
                    out,
                    "  v[{}]={};store(stack,v[{}],K{{64,0}},{length}ULL);",
                    target.0,
                    allocation(f, *site),
                    target.0
                )
                .unwrap();
            } else {
                let capacity = matches!(query, crate::types::SequenceQueryKind::Capacity);
                writeln!(out, "  v[{}]={};store(stack,v[{}],K{{64,0}},sequence_query(stack,{},{}ULL,{capacity}));", target.0, allocation(f, *site), target.0, place(source), stride).unwrap();
            }
        }
        Instruction::SequenceElement {
            fixed,
            source,
            index,
            index_kind,
            target,
            stride,
            alignment,
            cell,
        } => {
            let raw = cell.is_none();
            let selected = if let Some((length, ty)) = fixed {
                format!(
                    "array_cell(stack,{},byte_index(stack,{},{}),{length}ULL,Cell{{{}ULL,0,{stride}ULL,{alignment}ULL}})",
                    place(source),
                    place(index),
                    kind(*index_kind),
                    ty.index() + 1
                )
            } else {
                format!(
                    "sequence_cell(stack,{},byte_index(stack,{},{}),{stride}ULL,{alignment}ULL)",
                    place(source),
                    place(index),
                    kind(*index_kind)
                )
            };
            let value = if raw {
                selected
            } else {
                format!(
                    "component(stack,{selected},{})",
                    cell_layout(cell.as_ref().unwrap())
                )
            };
            writeln!(out, "  v[{}]={value};", target.0).unwrap();
        }
        Instruction::AppendSequence {
            sequence,
            item,
            stored,
            stride,
            alignment,
            cell,
            copy,
        } => {
            writeln!(
                out,
                "  {{ Ref descriptor={};Ref input={};",
                place(sequence),
                place(item)
            )
            .unwrap();
            writeln!(out, "  auto* home=descriptor.home?descriptor.home:stack;auto prepared=corbo_position_prepare(home,descriptor.address,0,{stride}ULL,{alignment}ULL);Ref cell_ref=binding_ref(prepared);").unwrap();
            if let Some(k) = copy {
                writeln!(
                    out,
                    "  Ref initialized=cell_ref;store(stack,initialized,{},load(stack,input,{}));",
                    kind(*k),
                    kind(*k)
                )
                .unwrap();
            } else {
                out.push_str(
                    "  Ref initialized=input;
",
                );
            }
            if let Some(c) = cell {
                writeln!(
                    out,
                    "  bind_cell(stack,cell_ref,{},initialized);",
                    cell_layout(c)
                )
                .unwrap();
            }
            writeln!(out,"  auto count=load(stack,view(stack,descriptor,8,8,8),K{{64,0}});if(count==UINT64_MAX)fail(\"sequence count overflow\");commit_backing(stack,descriptor,prepared,count+1,{stride}ULL);v[{}]=initialized;}}",stored.0).unwrap();
        }
        Instruction::ValueOf {
            binding,
            output,
            layout,
        } => {
            writeln!(
                out,
                "  v[{}]=component(stack,{},Cell{{0,0,{}ULL,{}ULL}});",
                output.0,
                place(binding),
                layout.size,
                layout.align
            )
            .unwrap();
        }
        Instruction::AddressOf {
            source,
            target,
            site,
        } => {
            writeln!(out, "  {{Ref address_source={};v[{}]={};bind_cell(stack,v[{}],Cell{{0,0,0,1}},address_source);}}", place(source), target.0, allocation(f, *site), target.0).unwrap();
        }
        Instruction::NativeCpp {
            workspace,
            parts,
            operands,
            ..
        } => native::emit(out, workspace, parts, operands),
        Instruction::AssignSelected { .. } => unreachable!("selected write survived CFG lowering"),
        Instruction::CaptureDeferred {
            definition,
            callee,
            target,
            site,
            captures,
            output,
            attachments,
            allocation_context: context,
            is_send,
        } => {
            out.push_str("  {\n");
            writeln!(out, "  Ref created={};", allocation(f, *site)).unwrap();
            for (field, source) in captures {
                writeln!(
                    out,
                    "  bind_cell(stack,created,{},{});",
                    cell_layout(field),
                    place(source)
                )
                .unwrap();
            }
            let count = info.functions[*callee].requirements.len();
            writeln!(out, "  Ref supplied[{}]{{}};", count.max(1)).unwrap();
            for (index, value) in attachments {
                writeln!(out, "  supplied[{index}]={};", location(value)).unwrap();
            }
            writeln!(out, "  static constexpr CorboFutureDefinition definition{{{definition:?},{{poll_deferred{callee},take_deferred{callee},drop_deferred{callee}}}}};").unwrap();
            writeln!(out,"  create_deferred{callee}(stack,created,{},supplied, {},{is_send},&definition);v[{}]=created;\n  }}",output.as_ref().map(location).unwrap_or("Ref{}".into()),allocation_context(context),target.0).unwrap();
        }
        // A yield is emitted by the shared CFG resumer.
        Instruction::Checkpoint { .. } => {}
        Instruction::AwaitDeferred {
            source,
            output,
            suspend,
            ..
        } => {
            if !suspend {
                writeln!(out,"  {{ auto* child=deferred_control(stack,{});if(!child || !corbo_task_complete(child->task))fail(\"task completion failed\");",place(source)).unwrap();
            } else {
                writeln!(out,"  {{ auto* child=deferred_control(stack,{});if(!child)fail(\"missing awaited activation\");if(corbo_task_poll_child(child->task,control->current)!=CORBO_READY){{",place(source)).unwrap();
                out.push_str("  control->status=CORBO_PENDING;return Ref{};}\n");
            }
            if resume {
                out.push_str("  child_pc=child->pc;\n");
            }
            writeln!(out,"  Ref taken=child->result;CorboTaskResult binding{{}};if(!corbo_task_take(child->task,&binding))fail(\"child launch failed\");v[{}]=taken; }}",output.0).unwrap();
        }
        Instruction::Finalize {
            source,
            plan,
            guards,
            region_capacity,
            ..
        } => {
            begin_cleanup(out, guards);
            writeln!(
                out,
                "  finalize_{plan}(stack,{},{});}}",
                place(source),
                allocation_context(region_capacity)
            )
            .unwrap();
        }
        Instruction::Evidence { .. } => unreachable!("proof operation survived scheduling"),
        Instruction::String {
            target,
            bytes,
            site,
        } => {
            out.push_str("  {\n");
            emit_bytes(&mut out, "literal_bytes", bytes);
            writeln!(out,"  auto data=corbo_address_static(literal_bytes,{}ULL,1);auto word=corbo_address_export(stack,data);",bytes.len()).unwrap();
            if let Some(site) = site {
                writeln!(out,"  v[{}]={};store(stack,view(stack,v[{}],0,8,8),K{{64,0}},word);store(stack,view(stack,v[{}],8,8,8),K{{64,0}},{}ULL);",target.0,allocation(f,*site),target.0,target.0,bytes.len()).unwrap();
            } else {
                writeln!(out,"  alignas(8) static const uint64_t descriptor[]={{reinterpret_cast<uintptr_t>(literal_bytes),{}ULL}}; (void)word;auto address=corbo_address_static(descriptor,16,8);v[{}]=Ref{{address,0,false,static_cast<unsigned char*>(corbo_address_pointer(stack,address,0,16,8))}};",bytes.len(),target.0).unwrap();
            }
            out.push_str("  }\n");
        }
        Instruction::View {
            target,
            root,
            parts,
        } => {
            writeln!(out, "  v[{}]={};", target.0, location(root)).unwrap();
            for part in parts {
                for (field, source) in &part.fields {
                    let source = match source {
                        ViewSource::Value(p) => place(p),
                        ViewSource::Descriptor(p) => location(p),
                    };
                    writeln!(
                        out,
                        "  bind_cell(stack,{},{},{});",
                        location(&part.destination),
                        cell_layout(field),
                        source
                    )
                    .unwrap();
                }
            }
        }
        Instruction::ByteRange {
            source,
            interval,
            endpoints,
            output,
            site,
        } => {
            let bounds = if let Some(r) = interval {
                format!("{}ULL,{}ULL", r.start, r.end)
            } else {
                let v = endpoints.as_ref().unwrap();
                format!(
                    "byte_index(stack,{},{}),byte_index(stack,{},{})",
                    place(&v[0].0),
                    kind(v[0].1),
                    place(&v[1].0),
                    kind(v[1].1)
                )
            };
            writeln!(
                out,
                "  v[{}]=byte_range(stack,{}, {}, {});",
                output.0,
                allocation(f, *site),
                place(source),
                bounds
            )
            .unwrap();
        }
        Instruction::InitializeBytes { target, backing } => {
            writeln!(
                out,
                "  initialize_bytes(stack,{},{});",
                place(target),
                location(backing)
            )
            .unwrap();
        }
        Instruction::Reserve(site) => {
            let a = &f.resources[indices[fi].resources[site]];
            writeln!(
                out,
                "  {}(stack,resource[{}],{}ULL,{}ULL,{}ULL);",
                if a.independent {
                    "reserve_static"
                } else {
                    "reserve"
                },
                site,
                a.layout.size,
                a.layout.align,
                a.tail
            )
            .unwrap();
        }
        Instruction::ReleaseUnselected { output, resources } => {
            // The plan proves the candidate set. Execution only selects which
            // slot survives. A view and its root may have different pointers.
            writeln!(out, "  {{ const Ref selected=v[{}];", output.0).unwrap();
            out.push_str("    const auto selected_slot = [&](const Ref& candidate) noexcept { return candidate.data && selected.data && selected.address.stack == candidate.address.stack && selected.address.slot == candidate.address.slot; };\n");
            for id in resources.iter().rev() {
                writeln!(out, "    if (!selected_slot(resource[{id}])) release(stack,resource[{id}]);").unwrap();
            }
            out.push_str("  }\n");
        }
        Instruction::Release(site) => {
            writeln!(out, "  release(stack,resource[{}]);", site).unwrap();
        }
        Instruction::Snapshot {
            register,
            index,
            source,
            kind: k,
            logical,
        } => {
            writeln!(
                out,
                "  r{}[{}]=load(stack,{},{});",
                register.index(),
                index,
                place(source),
                kind(*k)
            )
            .unwrap();
            if *logical && *index == 0 {
                writeln!(out, "  r{}[1]=r{}[0];", register.index(), register.index()).unwrap();
            }
            // Short-circuiting also supplies the RHS register on the skipped path.
            for saved in *index..=if *logical { 1 } else { *index } {
                if let Some(cell) = saved_operand(f, *register, saved) {
                    writeln!(
                        out,
                        "  store(stack,{cell},{},r{}[{saved}]);",
                        kind(*k),
                        register.index()
                    )
                    .unwrap();
                }
            }
        }
        Instruction::Constant { target, bits, .. } => {
            writeln!(out, "  v[{}]=constant({}ULL);", target.0, bits).unwrap();
        }
        Instruction::Alias { target, source, .. } => bind(&mut out, target, &place(source)),
        Instruction::BindStorage { target, site } => {
            writeln!(out, "  v[{}]={};", target.0, allocation(f, *site)).unwrap();
        }
        Instruction::Initialize { target, fields } => {
            for field in fields {
                writeln!(
                    out,
                    "  clear_cell(stack,{},{});",
                    place(target),
                    cell_layout(field)
                )
                .unwrap();
            }
        }
        Instruction::Compose {
            target,
            site,
            fields,
            discriminant,
            callable,
        } => {
            writeln!(out, "  v[{}]={};", target.0, allocation(f, *site)).unwrap();
            if let Some(code) = callable {
                writeln!(out,"  store(stack,view(stack,v[{}],0,8,8),K{{64,0}},reinterpret_cast<uintptr_t>(&invoke{code}));",target.0).unwrap();
            }
            if let Some(tag) = discriminant {
                writeln!(
                    out,
                    "  store(stack,view(stack,v[{}],{}ULL,4,4),K{{32,0}},{}ULL);",
                    target.0, tag.offset, tag.value
                )
                .unwrap();
            }
            for (field, source) in fields {
                writeln!(
                    out,
                    "  bind_cell(stack,v[{}],{},{ });",
                    target.0,
                    cell_layout(field),
                    place(source)
                )
                .unwrap();
            }
        }
        Instruction::Cleanup {
            callee,
            source,
            attachments,
            guards,
            allocation_context: context,
            ..
        } => {
            begin_cleanup(out, guards);
            if !attachments.is_empty() {
                let count = info.functions[*callee].requirements.len();
                writeln!(out, "  Ref supplied[{count}]{{}};").unwrap();
                for (id, value) in attachments {
                    writeln!(out, "  supplied[{id}]={};", location(value)).unwrap();
                }
            }
            writeln!(
                out,
                "  (void)f{callee}(stack,Ref{{}},{},{}.data{},{ });",
                place(source),
                place(source),
                if attachments.is_empty() {
                    ""
                } else {
                    ",supplied"
                },
                allocation_context(context)
            )
            .unwrap();
            out.push_str("  }\n");
        }
        Instruction::Vacant(_) => unreachable!("a vacant slot has no executable operation"),
        Instruction::Value {
            target,
            site,
            kind: k,
            value,
            register,
        } => {
            let operand = |index: usize, k: ValueKind| {
                saved_operand(f, *register, index)
                    .map(|cell| format!("load(stack,{cell},{})", kind(k)))
                    .unwrap_or_else(|| format!("r{}[{index}]", register.index()))
            };
            let expression = match value {
                Rvalue::Bits(bits) => format!("{bits}ULL"),
                Rvalue::ComputedBinary {
                    operator,
                    operands,
                    input,
                } => {
                    let expression = |index: usize| match &operands[index] {
                        ScalarInput::Place(p) => {
                            format!("load(stack,{},{})", place(p), kind(input[index]))
                        }
                        ScalarInput::Bits(bits) => format!("{bits}ULL"),
                    };
                    format!(
                        "binary(Op::{},{},{},{},{})",
                        binary(*operator),
                        kind(input[0]),
                        kind(input[1]),
                        expression(0),
                        expression(1)
                    )
                }
                Rvalue::Unary { operator, input } => format!(
                    "unary(Op::{},{},{})",
                    unary(*operator),
                    kind(*input),
                    operand(0, *input)
                ),
                Rvalue::Binary {
                    operator: B::LogicalAnd | B::LogicalOr,
                    ..
                } => operand(1, ValueKind::Bool),
                Rvalue::Binary {
                    operator,
                    left,
                    right,
                } => format!(
                    "binary(Op::{},{},{},{},{})",
                    binary(*operator),
                    kind(*left),
                    kind(*right),
                    operand(0, *left),
                    operand(1, *right)
                ),
            };
            writeln!(
                out,
                "  v[{}]={}; store(stack,v[{}],{},{});",
                target.0,
                allocation(f, *site),
                target.0,
                kind(*k),
                expression
            )
            .unwrap();
        }
        Instruction::Copy {
            target,
            source,
            site,
            kind: k,
        } => {
            writeln!(
                out,
                "  v[{}]={}; store(stack,v[{}],{},load(stack,{},{}));",
                target.0,
                allocation(f, *site),
                target.0,
                kind(*k),
                place(source),
                kind(*k)
            )
            .unwrap();
        }
        Instruction::Write {
            target,
            source,
            site,
            materialize,
            kind: k,
        } => {
            let source = if let Some(site) = materialize {
                writeln!(
                    out,
                    "  store(stack,{},{},load(stack,{},{}));",
                    allocation(f, *site),
                    kind(*k),
                    place(source),
                    kind(*k)
                )
                .unwrap();
                allocation(f, *site)
            } else {
                place(source)
            };
            if let Some(site) = site {
                writeln!(
                    out,
                    "  store(stack,{},{},load(stack,{},{}));",
                    allocation(f, *site),
                    kind(*k),
                    source,
                    kind(*k)
                )
                .unwrap();
                bind(&mut out, target, &allocation(f, *site));
            } else {
                writeln!(
                    out,
                    "  store(stack,{},{},load(stack,{},{}));",
                    place(target),
                    kind(*k),
                    source,
                    kind(*k)
                )
                .unwrap();
            }
        }
        Instruction::Call {
            callee,
            descriptor,
            arguments,
            output,
            result_site,
            result,
            attachments,
            allocation_context: context,
        } => {
            out.push_str("  {\n");
            if !attachments.is_empty() {
                let count = info.functions[*callee].requirements.len();
                writeln!(out, "  {{ Ref supplied[{count}]{{}};").unwrap();
                for (id, value) in attachments {
                    writeln!(out, "  supplied[{id}]={};", location(value)).unwrap();
                }
            }
            let dispatch = descriptor.is_some()
                || (!info.functions[*callee].exits.is_empty()
                    && info.functions[*callee].deferred.is_none());
            if dispatch && !resume {
                out.push_str("  uint64_t ignored_pc;\n");
            }
            if let Some(descriptor) = descriptor {
                writeln!(
                    out,
                    "  Ref invocation_args[{}]{{{}}};",
                    arguments.len().max(1),
                    arguments.iter().map(place).collect::<Vec<_>>().join(",")
                )
                .unwrap();
                write!(
                    out,
                    "  v[{}]=invoke_callable(stack,{}, {},invocation_args,{}",
                    output.0,
                    result.as_ref().map(location).unwrap_or_else(|| result_site
                        .map(|s| allocation(f, s))
                        .unwrap_or("Ref{}".into())),
                    place(descriptor),
                    if attachments.is_empty() {
                        "nullptr"
                    } else {
                        "supplied"
                    },
                )
                .unwrap();
            } else {
                write!(
                    out,
                    "  v[{}]=f{}(stack,{}",
                    output.0,
                    callee,
                    result.as_ref().map(location).unwrap_or_else(|| result_site
                        .map(|s| allocation(f, s))
                        .unwrap_or("Ref{}".into()))
                )
                .unwrap();
                for a in arguments {
                    write!(out, ",{}", place(a)).unwrap();
                }
                let function = &info.functions[*callee];
                for acquisition in &function.access.acquisitions {
                    let index = indices[*callee].parameters[&acquisition.slot];
                    let arg = &arguments[index];
                    let pointer = if arg.fields.is_empty() {
                        format!("argument_payload(v[{}])", arg.slot.0)
                    } else {
                        format!("{}.data", place(arg))
                    };
                    write!(out, ",{pointer}").unwrap();
                }
                if !attachments.is_empty() {
                    out.push_str(",supplied");
                }
            }
            write!(out, ",{}", allocation_context(context)).unwrap();
            if dispatch {
                out.push_str(if resume { ",child_pc" } else { ",ignored_pc" });
            }
            out.push_str(");\n");
            if !attachments.is_empty() {
                out.push_str("  }\n");
            }
            out.push_str("  }\n");
        }
    }
}

// A persistent intermediate lives in its typed frame cell from the
// instruction that computes it until the operator uses it. No first-poll
// reads or per-suspension scans of potentially uninitialized cells.
fn saved_operand(f: &Function, register: NodeId, index: usize) -> Option<String> {
    let field = f.deferred.as_ref()?.snapshots.get(&(register, index))?;
    Some(format!(
        "view(stack,frame,{}ULL,{}ULL,{}ULL)",
        field.offset, field.layout.size, field.layout.align
    ))
}

fn uses_runtime(info: &BackendInfo) -> bool {
    info.functions.iter().any(|f| {
        f.deferred.is_some()
            || f.blocks.iter().any(|b| {
                b.instructions
                    .iter()
                    .any(|i| matches!(i.instruction, Instruction::NativeCpp { .. }))
            })
    })
}

fn emit_deferred_declarations(out: &mut String, info: &BackendInfo) {
    writeln!(
        out,
        r#"[[maybe_unused]] static constexpr CorboRuntimeConfig runtime_config{{CORBO_RUNTIME_ABI_VERSION,{}U,{}ULL}};
static constexpr uint64_t region_default={}ULL;
[[maybe_unused]] static CorboRuntime* execution_runtime() noexcept {{
  return ::corbo::runtime.execution();
}}"#,
        info.runtime.worker_count, info.runtime.datastack_capacity, info.runtime.region_size
    )
    .unwrap();
    for (i, f) in info.functions.iter().enumerate() {
        if f.deferred.is_none() {
            continue;
        }
        writeln!(out,"struct DeferredState{i}:DeferredControl{{Ref v[{}]{{}},resource[{}]{{}},attached[{}]{{}},args[{}]{{}};}};",f.slots.max(1),f.resource_slots.max(1),f.requirements.len().max(1),f.parameters.len().max(1)).unwrap();
        writeln!(out, "static CorboPoll poll_deferred{i}(void*,CorboContext*) noexcept;
static void take_deferred{i}(void*,CorboContext*,CorboTaskResult*) noexcept;
static void drop_deferred{i}(void*,CorboContext*,CorboDropReason) noexcept;
static void create_deferred{i}(CorboStack*,Ref,Ref,const Ref*,uint64_t,bool,const CorboFutureDefinition* = nullptr) noexcept;").unwrap();
    }
}
fn emit_deferred_callbacks(out: &mut String, info: &BackendInfo, indices: &[EmissionIndex]) {
    for (i, f) in info.functions.iter().enumerate() {
        let Some(deferred) = &f.deferred else {
            continue;
        };
        writeln!(out,"static CorboPoll poll_deferred{i}(void* raw,CorboContext* ctx) noexcept {{\n  Ref frame{{ctx->frame,0,false,static_cast<unsigned char*>(raw)}};frame.home=ctx->frame_stack;auto* state=static_cast<DeferredState{i}*>(deferred_control(ctx->frame_stack,frame));state->current=ctx;state->result=f{i}(ctx->stack,state->output").unwrap();
        for (index, _) in f.parameters.iter().enumerate() {
            write!(out, ",state->args[{index}]").unwrap();
        }
        for acquisition in &f.access.acquisitions {
            let index = indices[i].parameters[&acquisition.slot];
            write!(out, ",argument_payload(state->args[{index}])").unwrap();
        }
        if !f.requirements.is_empty() {
            out.push_str(",state->attached");
        }
        out.push_str(
            ",state->allocation_context,state);state->current=nullptr;return state->status;\n}\n",
        );
        writeln!(out,"static void take_deferred{i}(void* raw,CorboContext* ctx,CorboTaskResult* result) noexcept {{Ref frame{{ctx->frame,0,false,static_cast<unsigned char*>(raw)}};frame.home=ctx->frame_stack;auto* state=static_cast<DeferredState{i}*>(deferred_control(ctx->frame_stack,frame));if(!state->result.immediate)*result=CorboTaskResult{{state->result.home?state->result.home:ctx->stack,state->result.address,0,0,0}};if(state->result.immediate && !{}){{result->constant=state->result.bits;result->is_constant=1;}}}}",f.return_kind==ValueKind::Unit).unwrap();
        writeln!(out,"static void drop_deferred{i}(void* raw,CorboContext* ctx,CorboDropReason reason) noexcept {{\n Ref frame{{ctx->frame,0,false,static_cast<unsigned char*>(raw)}};frame.home=ctx->frame_stack;auto* state=static_cast<DeferredState{i}*>(deferred_control(ctx->frame_stack,frame));CorboStack* stack=ctx->stack?ctx->stack:ctx->frame_stack;Ref* v=state->v;Ref* resource=state->resource;const Ref* attached=state->attached;Ref result=state->output;uint64_t allocation_context=state->allocation_context;(void)v;(void)resource;(void)attached;(void)result;(void)allocation_context;").unwrap();
        for (index, slot) in f.parameters.iter().enumerate() {
            writeln!(
                out,
                "[[maybe_unused]] Ref a{}=state->args[{index}];",
                slot.0
            )
            .unwrap();
        }
        out.push_str(" if(reason!=CORBO_DROP_CONSUMED){if(state->status==CORBO_READY){\n");
        for (exit, plan) in deferred.abandoned.iter().enumerate() {
            let Some(plan) = plan else { continue };
            if deferred.abandoned.len() > 1 {
                write!(out, " if(state->pc==UINT64_MAX-{exit}ULL)").unwrap();
            }
            writeln!(
                out,
                " finalize_{plan}(stack,state->result,allocation_context);"
            )
            .unwrap();
        }
        out.push_str(" }else if(state->pc==0){\n");
        for (field, plan) in &deferred.unstarted {
            writeln!(
                out,
                " finalize_{plan}(stack,component(stack,frame,{}),allocation_context);",
                cell_layout(field)
            )
            .unwrap();
        }
        out.push_str(" }else {switch(state->pc){\n");
        for (bi, block) in f.blocks.iter().enumerate() {
            for (ii, loc) in block.instructions.iter().enumerate() {
                let Some((pc, _)) = indices[i].resumes.get(&(bi, ii)) else {
                    continue;
                };
                let instructions = match &loc.instruction {
                    Instruction::Checkpoint { cancel, .. }
                    | Instruction::AwaitDeferred { cancel, .. } => cancel,
                    _ => unreachable!("only suspensions have resume addresses"),
                };
                writeln!(out, "case {pc}ULL:{{").unwrap();
                for instruction in instructions {
                    emit_instruction(out, info, indices, i, instruction, false);
                }
                out.push_str(" break;}\n");
            }
        }
        out.push_str("default:fail(\"missing deferred cancellation boundary\");}}}\n clear_descriptor(stack,frame,0);clear_descriptor(stack,frame,8);delete state;\n}\n");
        writeln!(out,"static void create_deferred{i}(CorboStack* stack,Ref frame,Ref output,const Ref* supplied,uint64_t allocation_context,bool is_send,const CorboFutureDefinition* definition) noexcept {{\n auto* state=new(std::nothrow)DeferredState{i};if(!state)fail(\"deferred control allocation failed\");state->frame=frame;state->output=output;state->allocation_context=allocation_context;(void)supplied;\n store(stack,view(stack,frame,0,8,8),K{{64,0}},reinterpret_cast<uintptr_t>(state));").unwrap();
        if f.return_kind != ValueKind::Unit {
            writeln!(
                out,
                " bind_cell(stack,frame,Cell{{0,8,{}ULL,{}ULL}},output);",
                f.return_layout.size, f.return_layout.align
            )
            .unwrap();
        } else {
            out.push_str("clear_descriptor(stack,frame,8);\n");
        }
        for (index, field) in deferred.captures.iter().enumerate() {
            writeln!(
                out,
                "state->args[{index}]=component(stack,frame,{});",
                cell_layout(field)
            )
            .unwrap();
        }
        for index in 0..f.requirements.len() {
            writeln!(out, "state->attached[{index}]=supplied[{index}];").unwrap();
        }
        writeln!(out,"static constexpr CorboFutureDefinition fallback{{\"deferred{i}\",{{poll_deferred{i},take_deferred{i},drop_deferred{i}}}}};state->task=corbo_future_create(execution_runtime(),frame.home?frame.home:stack,frame.address,definition?definition:&fallback,CorboTaskOptions{{uint32_t(is_send),0}});" ).unwrap();
        for index in 0..f.requirements.len() {
            writeln!(out," if(supplied[{index}].data) corbo_future_attach(state->task,supplied[{index}].home);").unwrap();
        }
        out.push_str("}\n");
    }
}

fn reserve_attached(out: &mut String, f: &Function) {
    if !f.requirements.is_empty() {
        writeln!(out, "  Ref attached[{}]{{}};", f.requirements.len()).unwrap();
        for r in &f.requirement_resources {
            let size = match r.size {
                CallbackSize::Fixed(n) => format!("{n}ULL"),
                CallbackSize::CallerCapacity { fallback: Some(n) } => format!("{n}ULL"),
                CallbackSize::CallerCapacity { fallback: None } => "callback_capacity(0,0)".into(),
            };
            writeln!(
                out,
                "  reserve(stack,attached[{}],{size},{}ULL,{}ULL);",
                r.id, r.alignment, r.tail
            )
            .unwrap();
        }
    }
}

fn release_call(out: &mut String, f: &Function) {
    for r in f.requirement_resources.iter().rev() {
        writeln!(out, "  release(stack,attached[{}]);", r.id).unwrap();
    }
    out.push_str("  release(stack,result);\n");
}
