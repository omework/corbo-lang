# Independent storage verification

[Stage contract](../stages/132-independent-storage.md) · [Client](../../stdlib/tests/weak_handler.crb)

## Core and API coverage

| Boundary | Evidence |
| --- | --- |
| Core grammar and inference | Source-driven tests compile the storage alias, overloaded and generic constructors, conditional `*` and named lookup. Invalid provider declarations and checked runtime operations are rejected. |
| Core ownership | Failed compilation covers double acquisition, free during acquisition, definitive movement of a temporary payload, a fabricated successful payload, non-send targets and nested scope limits. |
| Core placement | A growing target survives the creating function and grows again after restitution. A retained input cannot be placed in storage prepared only at constructor entry. A nested lexical replacement is rejected directly and through helpers. Updating the existing scalar still works. |
| Std | The standalone WeakHandler client checks scalar independence, repeated lookup, immutable native handoff, stale resolution and exactly one cleanup per allocation. The expected bytes are 42 and 43. |
| C++ runtime | The native harness checks const fields, immutability of the typed identity, release on another thread, reentrant stale lookup from cleanup, generation reuse and return to the original reserved byte count. |
| Scope independence | The native client saves a key by value, discards the original Corbo descriptor and releases the first allocation only after a second one has been constructed. The cleanup trace is AB. |

## Results

The broad Cargo run passed all 2,189 tests across the library (1,784),
backend (204), diagnostics (20), evolving state (27), LSP (10), packages
(140) and runtime (4). A subsequent placement regression exposed the
possibility of a lexical replacement surviving in an independent object.
After adding the attachment check and that regression, all 1,784 library
tests, all six WeakHandler package tests and the standalone std client
passed again. The broad run preceded that final check.

## Reproduction

```sh
cargo test --lib --test runtime --test packages --test backend --test diagnostics --test lsp --test evolving --no-fail-fast
cargo test --test packages weak_handler
cargo test --test runtime
cargo build
python3 stdlib/tests/run.py --compiler target/debug/corboc weak_handler
python3 scripts/stdlib_docs.py --check
```

The default macOS 27.3 SDK was incompatible with the installed linker's
TAPI reader. Standalone CMake tests used the installed macOS 26.5 SDK
with `CMAKE_OSX_SYSROOT`. Both the C ABI client and the C++17 runtime
suite passed. A Clang syntax-only probe rejected attempts to increment
`slot` and add to `generation` through `corbo::StaticAddress<int>`.

Coverage is local to the macOS arm64 host. It does not establish safety
for unsynchronized native access or keys passed between separate runtime
instances. No concurrent lookup and free race is supported.
