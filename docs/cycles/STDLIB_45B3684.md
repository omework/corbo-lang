# Standard library import at 45b3684

**Scope** — Library, documentation, examples and test tooling. The compiler,
grammar and earlier language specification remain separate. Use
[corboc-rs at 45b3684](https://github.com/omework/corboc-rs/tree/45b3684801b8558a8dec37d77bf64a443848b780)
with [this library](../../stdlib/README.md).

The import includes all 142 Corbo sources, native support, notices, the
migration ledger and the test corpus. The three external test fixtures live
in [reproducers](../reproducers). Test launchers default to the sibling
compiler. Native support is embedded when the compiler itself is built.
See [compiler setup](../COMPILER_REPOSITORY.md) before changing that code.

## Evidence

| Check | Result |
| --- | --- |
| [Migration ledger](../../stdlib/MIGRATION.md) against the original library | All 107 prior paths accounted for. The reference digest matched. |
| Module imports through C++ emission | 64 modules on each target. macOS arm64 and Linux x86-64 each selected 136 files. Windows x86-64 selected 138. |
| [README package](../../examples/ownership/batch/src/main.crb) | Checked, emitted C++, built and returned 42 on macOS arm64. |
| Read `batch.values[0]` before `pending.join()` | Rejected by ownership validation with `Unavailable` at the field access. |
| Async, collection and UTF-8 guide snippets | Native programs returned 42. The two fragments ran inside small drivers with imports and result checks. |
| Selected std clients on macOS arm64 | 25 passed in groups of 14, 10 and 1. The runner also checked associated invalid programs. |
| POSIX socket cleanup | TCP 3, split TCP 3, UDP 2 and error paths 7 descriptors. Each closed exactly once. |
| Standalone runtime with AppleClang 17, Release | Both CTest cases passed, including C ABI coverage. |

## Reproduce

From the repository root, build the release compiler as in the
[README](../../README.md). Run its example and the following checks.
The optional reference argument takes the original source directory retained
before the import. Without it, inventory still verifies the ledger and target
selections.

```sh
compiler=../corboc-rs/target/release/corboc-rs
python3 scripts/stdlib_docs.py --check
python3 stdlib/tests/inventory.py "$compiler"
# Optional additional comparison
# python3 stdlib/tests/inventory.py "$compiler" --reference /path/to/original/stdlib/src
python3 stdlib/tests/run.py --compiler "$compiler" vector vector_cleanup pool map string_range string_split partial babi thread_spawn buffered_reader http_limits hex binary empty
python3 stdlib/tests/run.py --compiler "$compiler" iter_map map_key process async_timer sync async_sync base64 http_outcomes public_file gzip_stream
python3 stdlib/tests/run.py --compiler "$compiler" tcp_split
python3 stdlib/tests/socket_cleanup.py
cmake -S stdlib/native/runtime -B build/std-native -DCMAKE_BUILD_TYPE=Release
cmake --build build/std-native
ctest --test-dir build/std-native --output-on-failure
```

Local loopback must be permitted for the socket tests. The native runtime
build used the macOS 26 SDK. If the default SDK is incompatible with the
installed linker, set `SDKROOT` to a compatible SDK before configuring CMake.

This run sampled the native suite. Native Linux and Windows execution, the
remaining clients, extended tests and independent safety audits are outside
this evidence. C++ emission alone establishes no native platform result.
