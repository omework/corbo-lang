# Future waits and launch handles

[Stage 121](../stages/121-async-execution.md) describes the check.
The [async guide](../guides/ASYNC_API.md) shows where to launch the outer
job. Verification used the release build on macOS arm64 with the standard
library in this checkout.

## Compiler

The [diagnostic tests](../../tests/diagnostics.rs) reject direct calls,
method results, named Futures, and generic wrappers that try to join an
ordinary Future. They also cover missing `.await` and suspension outside
an async body. The [editor test](../../tests/lsp.rs) opens an invalid
`.join()`, checks the suggested fix and replaces it with `.await`. The next
document version has no diagnostics. A method named `join` on a user-defined
struct still works.

The [async backend tests](../../tests/support/backend_async.rs) exercise
Babi handles through generic helpers, restitution across suspension,
non-send local state, nested error propagation and cleanup. The placement
test uses the actual [Babi launch signature](../../stdlib/src/babi/launch.crb).
The [package tests](../../tests/packages.rs) cover receiving scopes, mutex
guards and lifecycle methods.

Across the release runs, 2,102 distinct Rust tests passed. This includes
1,762 unit tests, 192 backend tests, 96 package tests, 27 evolving-state
tests, 13 diagnostics tests, nine LSP tests and three runtime tests.
The first backend run exposed a generic helper whose result could not be
inferred. The corrected test awaits inside the application and passes the
launched handle to a generic join helper. The async backend suite was rerun
after that correction.

Reproduce the compiler and native tests with the following commands.

```sh
cargo test --release --locked --lib --test evolving --test diagnostics --test runtime --test lsp
cargo test --release --locked --test backend --test packages
```

## Standard library and examples

The 23 selected std clients passed along with their negative checks,
including the [await-only blocking completion](../../stdlib/tests/negative/babi_blocking_join.crb).
[Windows socket setup](../../stdlib/tests/fixtures/windows/iocp.crb) and
[channel setup](../../stdlib/tests/async_sync.crb) transfer initialized
inputs to the async body. See the [open placement issue](../ISSUES.md#persistent-storage-for-synchronous-results-across-suspension).

The README checks built and ran 31 positive programs and verified six
expected diagnostics. All 90 Linux and Windows checks generated C++ on
both x86-64 and arm64. Those checks do not run target binaries.

```sh
cargo build --release --locked
python3 scripts/stdlib_docs.py --check
python3 scripts/check_readme.py --compiler target/release/corboc
python3 stdlib/tests/run.py --compiler target/release/corboc \
    babi babi_cleanup babi_error babi_exit babi_required babi_input babi_branch \
    babi_block thread thread_spawn thread_sync async_file async_udp async_tcp \
    async_timer public_constructors partial scheduler async_tcp_split async_sync \
    providers executor async_buffered
python3 stdlib/tests/targets.py target/release/corboc
```
