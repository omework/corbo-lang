# Corbo by example

Verified the [English](../../README.md) and [French](../../README-fr.md) tours
on macOS arm64 with the release compiler from `cd03de0` and the working tree
standard library. This documentation change introduces no language or API rules.

```sh
python3 scripts/stdlib_docs.py --check
python3 scripts/check_readme.py --compiler target/release/corboc
```

The two tours contained the same 37 programs in the same order. The four
examples mirrored from [examples](../../examples) matched their source files.
All 31 positive programs built and ran with the expected exit status and
standard output, including the cleanup example which printed 2 before 1.
The six negative programs produced the expected diagnostics.

| Example | Rule | Diagnostic |
| --- | --- | --- |
| mask | A temporary acquisition still controls the value | E0402 |
| missing | A constructor leaves a field uninitialized | E0414 |
| readonly | A read-only parameter cannot be changed | E0501 |
| moved | A retained argument is unavailable to the caller | E0401 |
| conflict | Two acquisitions select the same element | E0406 |
| local | A non-send value cannot satisfy a send parameter | E0309 |

Separate runs confirmed that `half(83)` and `score(0)` exit with 1. Adding
the missing initialization, removing the read restriction and selecting
different array elements produced exit codes 0, 0 and 42 respectively.

The entry-point revision also passed all 37 checks. A plain `fn main() {}`
finished with status zero. Removing the region budget from the file example
still allowed it to run. Removing it from the growing collection examples
without a local budget produced `E0604`. The point vector built and ran with
only a block-level `stack_region` budget.

These checks cover the examples on this host. They do not exercise other
platforms or the complete compiler and standard library suites.
