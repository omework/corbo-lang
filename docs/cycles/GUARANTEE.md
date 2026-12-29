# GUARANTEE-01 verification

This is a core statement. It adds no std API. The [language rule](../../specs/RULES.md#establishing-a-fact-with-guarantee)
defines the success and failure paths. [Stage 34](../stages/34-ownership-flow.md#guarantee)
describes the implementation.

## Evidence

| Check | Expected observation |
| --- | --- |
| Grammar and AST | A statement with one expression child and a separate statement span. The name is reserved. |
| Type and diagnostic tests | Reject a numeric test and point to the condition. Reject a false literal, contradictory comparisons and a disjunction after both operands are ruled out. Accept a disjunction with one possible success. |
| Constant evaluation | Resolve a declared constant and target layout. A false result gives E0705. Failed evaluation publishes no constants. |
| Guarded facts | Excluding two orders forces the third. A write invalidates current evidence. A disjunction with an unrelated flag cannot establish disjointness. |
| Native execution | Distinct indices return 42 after both cells are updated and restituted. Equal indices terminate at line 2, column 5. A condition with a side effect executes once and short circuit skips the second call. |

Reproduce the focused tests from the repository root with
`cargo test --locked --lib --test diagnostics --test backend guarantee`.
The native clients are in [backend_arrays.rs](../../tests/support/backend_arrays.rs).

Additional local checks compared the six integer comparisons against all six
reversed comparisons. For each of the 36 pairs, the expected answer came
from the three possible orders of two integers. The compiler rejected exactly
the pairs with no possible order. A loop with a changing condition failed on
the second iteration. The release build of the update client returned 42
with indices 0 and 1, and terminated with `guarantee failed at 2:5` for 1 and 1.

The proof covers facts representable by current flow and constant analysis.
For example, the compiler can reject `i != i` for an integer but does not
track every numeric value stored in a mutable variable. Unresolved conditions
are still evaluated at runtime. These checks cover the local native target.

## Completed checks

- `RUSTFLAGS=-Dwarnings cargo test --offline --locked --no-fail-fast`
  passed all 2,160 tests, including 197 backend and 122 package tests.
- All ten annotated programs in `specs/RULES.md` produced their expected
  exit status or diagnostic using the documentation verifier.
- A native Babi client suspended in `guarantee(ready(n).await);`, resumed
  successfully and returned 42.
- `npm test` in `ide/vscode` passed all ten tests, including the control
  keyword check for the shared TextMate grammar. No IDE was launched.
