# README programs and specification snapshot

The [English](../../README.md) and [French](../../README-fr.md) examples
ran on macOS arm64 with [corboc-rs 7e197ea](https://github.com/omework/corboc-rs/tree/7e197ea1b110b9c1b4c9848487bdad0ac9af4069)
and this checkout's library. All four passed source checking, native build
and execution. The final column gives both the expected and observed exit code.

| Program | What it exercises | Exit |
| --- | --- | ---: |
| [Batch](../../examples/current/src/main.crb) | Change a disjoint field while a Future holds the vector | 42 |
| [Budget](../../examples/readme/budget/main.crb) | Append three integers and sum the stored values | 36 |
| [Range](../../examples/readme/range/main.crb) | Select two UTF-8 bytes and append after restitution | 0 |
| [Workers](../../examples/readme/workers/main.crb) | Schedule two Futures and join both | 42 |

From the repository root, with the [matching compiler](../COMPILER_REPOSITORY.md)
on PATH, run the following in a POSIX shell.

```sh
set -e
mkdir -p build
check_example() {
    corboc-rs check "$1" --stdlib-dir stdlib/src
    corboc-rs build "$1" --stdlib-dir stdlib/src -o build/readme-example
    code=0
    ./build/readme-example || code=$?
    test "$code" -eq "$2"
}

check_example examples/current 42
check_example examples/readme/budget/main.crb 36
check_example examples/readme/range/main.crb 0
check_example examples/readme/workers/main.crb 42
python3 scripts/stdlib_docs.py --check
```

The documentation check compares both sets of listings with the runnable
sources and checks the generated source indexes. The [snapshot](../../specs/)
matched the names and bytes of all 22 Markdown files at the compiler root.
Compiler-relative links retain their original paths. These checks cover
this host and these examples. The earlier platform results are recorded
[separately](STDLIB_45B3684.md).
