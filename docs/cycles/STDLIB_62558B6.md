# Standard library and runtime at 62558b6

This snapshot pairs the [release compiler](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd)
with the Corbo sources, native support, runtime and client fixtures from
that same revision. The launchers here look for a sibling compiler checkout.
The [build guide](../COMPILER_REPOSITORY.md) explains when to rebuild it.

The [specifications](../../specs/) reproduce all 22 root Markdown files
byte for byte. The [stage documentation](../stages/README.md) includes
the result contract migration, backend cleanup and method lifecycle changes.
Compiler-only files and measurement logs are linked to their source revisions.
Earlier cycle reports describe the revisions they tested.

## Results

| Check | Observed result |
| --- | --- |
| Source comparison | All 142 Corbo library files, native sources and test fixtures matched. Three guides and five launchers use local paths or instructions. |
| Generated docs | Both README listings and the std and runtime indexes matched their sources. |
| README examples on macOS arm64 | All four passed check, native build and execution. |
| Runtime on macOS arm64 | Both CTest cases passed, covering C++ and the C ABI. |
| Default std suite on macOS arm64 | 170 of 171 passed. Only `async_sync` failed. |
| Module inventory | The ledger covered 107 original files. All 64 modules passed import and C++ emission on each target, using 136 source files on macOS arm64 and Linux x86_64 and 138 on Windows x86_64. |
| Linux and Windows C++ emission | 86 of 90 passed. The same async mutex client failed on both x86_64 and aarch64 for each OS. |
| POSIX socket cleanup | 18 acquisitions and exactly one successful close each across TCP, split TCP, async split TCP, UDP and error paths. |
| OpenSSL loopback | Client, server, rejection of an invalid hostname and rejection of an untrusted peer passed. |

The default suite includes expected diagnostic and runtime failures. Each
case ran through the repository runner, with up to four clients in parallel.
The six opt-in extended vectors were outside this run. The platform runner
stops on its first failed command. A separate pass ran every listed pair
with the same C++ output, Windows ABI and IOCP cancellation checks to count
all outcomes. Linux and Windows executables were not run.

## Open issue with async locking

The [async synchronization client](../../stdlib/tests/async_sync.crb) fails
ownership validation with E0403 at [Mutex.lock](../../stdlib/src/sync/asyn/mutex.crb#L26).
It forwards a scoped guard through `acquire(self.inner).await`. The compiler
rejects the guard leaving the permitted scope before native compilation.
The same client failed against the original compiler checkout and its own
stdlib. The [blocking client](../../stdlib/tests/sync.crb) passed.
The synchronized code and expected outcome remain unchanged.

From the root of this checkout, after [building the compiler](../COMPILER_REPOSITORY.md),
reproduce the diagnostic with the following command.

```sh
compiler=../corboc-rs/target/release/corboc
"$compiler" check stdlib/tests/async_sync.crb --stdlib-dir stdlib/src
```

## Verification commands

Run each check separately so a failure in one suite does not skip the others.

```sh
compiler=../corboc-rs/target/release/corboc
python3 scripts/stdlib_docs.py --check
cmake -S stdlib/native/runtime -B build/runtime -DCMAKE_BUILD_TYPE=Release
cmake --build build/runtime
ctest --test-dir build/runtime --output-on-failure
python3 stdlib/tests/inventory.py "$compiler"
python3 stdlib/tests/run.py --compiler "$compiler"
python3 stdlib/tests/socket_cleanup.py --compiler "$compiler"
python3 stdlib/tests/provider.py "$compiler"
python3 stdlib/tests/targets.py "$compiler"
```

Use the [OpenSSL adapter](../../stdlib/native/openssl-cxx) prerequisites for
the provider test. To run the four README programs, compare each program's
exit code with the value it computes.

```sh
compiler=../corboc-rs/target/release/corboc
mkdir -p build
check_example() {
    "$compiler" check "$1" --stdlib-dir stdlib/src || return 1
    "$compiler" build "$1" --stdlib-dir stdlib/src -o build/readme || return 1
    result=0
    ./build/readme || result=$?
    printf '%s returned %s (expected %s)\n' "$1" "$result" "$2"
    test "$result" -eq "$2"
}
check_example examples/current 42
check_example examples/readme/budget/main.crb 36
check_example examples/readme/range/main.crb 0
check_example examples/readme/workers/main.crb 42
```
