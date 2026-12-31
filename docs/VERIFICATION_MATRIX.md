# Verification matrix

| Scope | Evidence |
| --- | --- |
| [Shared runtime](stages/133-shared-runtime.md) | Corbo and C++ startup, external threads, nested contexts, executor reuse, draining shutdown and shared-library identity |
| [Independent storage](cycles/INDEPENDENT_STORAGE.md) | Constructor placement, conditional acquisition and restitution, const ABI, scope exit, generation reuse and explicit release. |
| [C++ std transfers](cycles/CPP_STD_TRANSFERS.md) | Public header probes, per-type native input and output checks, nested regions and resource cleanup. |
| [CPP-SCOPE-01](cycles/NATIVE_SCOPES.md) | Native attachment, typed cleanup, immediate and threshold decommit, live boundary pages and stored String lifetime. |
| [Enum conditions](cycles/ENUM_CONDITIONS.md) | Variant identity, nested tests, read-only guards, temporary payloads, restitution, postfix evaluation order and native execution. |
| [GUARANTEE-01](cycles/GUARANTEE.md) | Typed Boolean, static rejection, path facts, mutation invalidation, short circuit and fatal failure in native code. |
| [Dynamic index facts](stages/74-array-partial-availability.md#dynamic-index-facts) | `cargo test --lib guarded_facts_survive` exercises transactional rollback. `cargo test --lib --test backend dynamic_indices` covers reachable comparisons, mutation, joins, loops, fields and native execution. |
| [Compact fixed-array ownership](stages/125-fixed-arrays.md#one-array-resource) | `cargo test --lib fixed_array`, `cargo test --test packages fixed_array`, `cargo test --test diagnostics fixed_arrays` and `cargo test --test backend arrays::` cover resource counts, acquisition conflicts, stored handles, placement and native cleanup. |
| [Indexed method calls and enum state](stages/57-enum-backend.md#equality-and-repeated-replacement) | `cargo test --test packages indexed_receivers` covers field inference, indexed receivers, tag comparisons and replacements, read restrictions and permanent move rejection. |
| [Conditional bindings](cycles/LET_CONDITIONS.md) | Both operators, origin checks, source masking, control-flow exits and native cleanup. |
| [Iterator and array loops](cycles/ARRAY_ITERATION.md) | Direct and factory cursors, generic specialization, fixed and growing arrays, suspension, restitution, cleanup and rejection tests. |
| [Future waits and launch handles](cycles/FUTURE_WAITS.md) | Compiler tests, 23 native std clients, 37 README examples and 90 cross-target C++ emission checks. |
| [Corbo by example](cycles/README_EXAMPLES.md) | 31 native executions and 6 expected diagnostics on macOS arm64. English and French programs match. |
| [Scoped results and async mutex guards](stages/116-caller-scope.md#verification) | 2,100 Rust tests, 171 default std clients on macOS arm64 and 90 C++ emission checks for Linux and Windows passed. |
| Single checkout, compiler, examples and std | [Consolidation](cycles/CONSOLIDATION.md) |
| Pre-merge std baseline | [Checks at 62558b6](cycles/STDLIB_62558B6.md) |
| Contract highlighting | [IntelliJ and VS Code tests](cycles/CONTRACT_COLORS.md) |
| Editor integration | [IntelliJ](cycles/INTELLIJ_0_1.md) · [VS Code](cycles/VSCODE_0_3.md) |

[Full pre-consolidation record](https://github.com/omework/corbo-lang/blob/pre-consolidation/docs/VERIFICATION_MATRIX.md)
