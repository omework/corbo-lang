# Contributing to Corbo

Run commands from the repository root. The [build guide](docs/COMPILER_REPOSITORY.md)
covers the toolchain and executable examples. Keep a change and the tests,
documentation and editor support it needs in the same commit.

| Area | Source | Verification |
| --- | --- | --- |
| Grammar, parser and CST | [Grammar](compiler/src/corbo.ebnf) · [CST](compiler/src/cst) | Rust unit tests and a source fixture |
| Semantic passes and backend | [Compiler](compiler/src) · [Stage contracts](docs/stages/README.md) | [Integration tests](tests) through the normal driver |
| Standard library | [Corbo source](stdlib/src) | [Standalone clients](stdlib/tests) |
| Platform runtime | [Native source](stdlib/native/runtime) | CTest including the C ABI |
| Editor tooling | [Plugins](ide/README.md) | Extension tests and live LSP checks |

## Local checks

```sh
cargo build --release --locked
cargo test --release --locked
python3 scripts/stdlib_docs.py --check
python3 stdlib/tests/run.py --compiler target/release/corboc
cmake -S stdlib/native/runtime -B build/runtime -DCMAKE_BUILD_TYPE=Release
cmake --build build/runtime
ctest --test-dir build/runtime --output-on-failure
(cd ide/vscode && npm ci && npm test)
```

The [IntelliJ guide](ide/intellij/README.md) covers SDK requirements and live
LSP checks. The [library guide](stdlib/README.md#running-the-migration-tests)
lists cross-target checks and opt-in extended tests. Review the
[verification matrix](docs/VERIFICATION_MATRIX.md) for active failures.

## Documenting a change

Read the [specifications](specs/README.md) and [validation guidelines](docs/VALIDATION_GUIDELINES.md).
Record changes to language rules in the relevant specification and explain
implementation details in the corresponding stage guide. Update the [issue
ledger](docs/ISSUES.md) with a reproducer when a defect appears. Record test
scope and results in [cycle reports](docs/cycles) and the verification matrix.
Use [the documentation guide](docs/DOCUMENTING.md) to refresh generated indexes.

## Repository history

The consolidation merge joins both original histories. Its first parent is
the language repository at `2e1ff51`. Its second is the Rust compiler at
`62558b6`. The [pre-consolidation tag](https://github.com/omework/corbo-lang/tree/pre-consolidation)
retains the old implementations, original tests, examples and validation archive.
To inspect those files without switching your checkout, use
`git show pre-consolidation:CORE_GRAMMAR.ebnf`. For the earlier compiler
history, use `git log 62558b6 -- src`.
