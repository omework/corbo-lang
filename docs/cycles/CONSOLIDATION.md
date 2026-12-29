# Consolidating the compiler and language repository

The merge retains both histories. The [archive](https://github.com/omework/corbo-lang/tree/pre-consolidation)
identifies the first parent, `2e1ff51`. The compiler parent is
[62558b6](https://github.com/omework/corbo-lang/commit/62558b660c63aaef123fec9e203a3e006c618ebd).
Use the [root manifest](../../Cargo.toml) for the compiler, CLI and LSP.
Runtime source stays in [stdlib/native](../../stdlib/native).
The [specification index](../../specs/README.md) replaces the separate snapshot.

## Evidence

Checks ran in an isolated worktree on macOS arm64 with the release compiler.
The [example commands](../COMPILER_REPOSITORY.md) and
[contribution guide](../../CONTRIBUTING.md) reproduce the main checks.

| Check | Result |
| --- | --- |
| Rust suite | All 2,096 tests passed, including 191 backend cases and two doctests. |
| Default std suite | 170 of 171 passed. Only `async_sync` failed. |
| Module inventory | All 64 modules selected per target passed on macOS arm64, Linux x86_64 and Windows x86_64. The migration ledger covered all 107 original files. |
| Target emission | 86 of 90 cases passed for Linux and Windows on x86_64 and aarch64. The same async mutex client failed on all four targets. |
| Documentation | Both generated indexes and the README listings matched their sources. All 263 Markdown pages passed a local file link check. |
| Installation | A clean Cargo installation prefix produced `bin/corboc`. The installed executable checked the batch package from outside the checkout. |
| Examples | Batch 42, budget 36, text 0, workers 42, IPv4 42, local CMake library 42. Each passed check, native build and execution. |
| Native runtime | Both CTest cases passed, including the C caller. |
| Loopback | Each of 18 descriptors closed once. TLS client, server, invalid hostname and untrusted peer checks passed. |
| Editors | All 10 VS Code tests passed. RustRover SDK archive, provider, color and live LSP checks passed. No interactive IDE session was tested. |

A second install from a clean Git export verified the manifest and embedded
sources independently of the worktree. Source comparison against the compiler
parent confirmed that the runtime, library and grammar were unchanged.
The production Rust edits adjust paths to the same files.

The compiler run used `cargo test --release --locked --offline --no-fail-fast`
with five test threads. The default std runner ran one client per invocation,
with up to three in parallel. Six extended cases were outside this run. A
separate driver ran all pairs from [targets.py](../../stdlib/tests/targets.py)
with the same emitted-file, Windows ABI and IOCP checks so the first failure
would not stop the remaining checks. These are cross-target C++ generation
results. Native execution was limited to macOS.

## Compiler regression tests

An optimized build exposed a trait-object identity assertion in
[the type resolver test](../../compiler/src/type_resolver/tests.rs).
Comparing two Rust trait-object pointers can also compare their vtables.
The test now checks the concrete whole parameter type and compares the
original AST parameter's address with the resolved declaration's address.
The production lookup is unchanged.

The [parallel compiler fixture](../../tests/packages/parallel.rs) assumed
unit 0 started first. When unit 1 finished before unit 0 began, the test
reported one worker even with a two-worker pool. The fixture now waits for
both starts before allowing unit 1 to finish. Unit 0 still waits for unit 1
to finish, preserving the failure-order test. The three parallel tests passed
six consecutive runs. The production worker pool is unchanged.

## Async mutex failure at consolidation

The [scope revision](../stages/116-caller-scope.md#receiving-a-scoped-result)
subsequently resolved this failure. The counts above record the merge baseline.

[The pre-merge baseline](STDLIB_62558B6.md) recorded E0403 in
[Mutex.lock](../../stdlib/src/sync/asyn/mutex.crb#L26). The same client
failed during this consolidation. Ownership validation rejects returning
the scoped guard through the async helper. The blocking client passed.
The positive async test remains in the default suite.

```sh
target/release/corboc check stdlib/tests/async_sync.crb --stdlib-dir stdlib/src
```
