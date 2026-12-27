# Type-resolution orchestration and completion

`TypeAnalyzer::resolve(&mut Program)` requires completed symbol resolution. It
orchestrates declaration typing, generic validation, partial selection, feature
checking, basic expressions, operators, members, callable values, calls/closures,
value protocols/body consistency, numeric values, concrete generic bodies and
[send marker validation](38-parameter-qualifiers-send.md).
The sequence is explicit; individual stages do not invoke previous stages to
reconstruct inputs. The orchestrator invokes no parser, AST builder or lexical
resolver.

```rust
use corboc_rs::{Program, type_analysis::{TypeAnalyzer, TypeAnalysisError}};

pub fn resolve_types(program: &mut Program) -> Result<(), Vec<TypeAnalysisError>> {
    TypeAnalyzer::new().resolve(program)
}
```

The orchestrator drafts a Program clone and publishes only after every pass and
completion check succeeds. A failure preserves all resources present at entry.
TypeAnalysisError carries the source NodeId/span, stage, diagnostic text and an
optional concrete BodyKey. Symbols, source values, locations and CST origins are
not rebuilt or reassigned.

`Program::has_type_resolution()` / `Program::typing().is_complete()` are the final
status. Per-pass flags mean that pass processed its input, not that every later
obligation is settled. Completion rejects unresolved concrete expressions/type
equalities, nominal/tuple operators, missing numeric targets and unsupported
concrete feature requirements, non-send contract arguments and unresolved
concrete send requirements. The scalar operator matrix and [primitive extension methods](117-primitive-extensions.md)
are independent. Only loaded std declarations contribute methods to a
builtin namespace.

Earlier tables remain stage outputs. A generic-pass deferred method application
may have its effective result in the later member/callable/call table. Dependent
prototype obligations remain on uninstantiated templates; actual bodies are
available separately under BodyKey. Consumers must select the appropriate
context instead of treating a template's provisional type/default as concrete.

Upstream successful publication invalidates final completion. Failed mutations
and interning an already existing type preserve results. Rerunning the full
orchestrator is deterministic.

This completes type resolution for the implemented grammar and the established
protocols. Ownership/availability and restitution proofs, loop/return path
validity, exhaustiveness/reachability, constant execution, cumulative Error
composition, layout/lowering and C++ generation remain separate work. The CLI
still only inspects the grammar; this pass is a library API.

End-to-end tests exercise mixed calls/closures/members, instantiated arithmetic,
nominal rejection, dependent callback inference, completion diagnostics,
transactionality, source preservation, prerequisites, reruns and invalidation.

## Shared type shapes

**Approved for this loop. Implementation pending.** Ownership preparation
currently builds the [shape table](35-ownership-analysis.md#semantic-shapes-and-scope-identities).
Move construction to the end of type resolution and publish the table in
`Program` together with the resolved types. Ownership validation and memory
planning will read the same saved table by `TypeId`.

Keep `ValueShape` as the description of a type's components. Preserve concrete
generic substitutions, selected field paths, sequence element types, captures
and finite recursion boundaries. Account for concrete types first introduced
by ownership lowering before switching consumers. Verify that every required
shape is available when type resolution succeeds and that neither consumer
needs to reconstruct it.

Live ownership, masking and restitution remain in ownership validation.
Physical sizes, alignment and placement remain in memory planning.
