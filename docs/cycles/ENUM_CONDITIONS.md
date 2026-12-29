# Enum conditions and postfix control flow

[Specification](../../specs/RULES.md#inspecting-and-decomposing-an-enum) ·
[Flow](../stages/34-ownership-flow.md#enum-conditions-and-temporary-payloads) ·
[Backend](../stages/57-enum-backend.md#enum-conditions)

| Check | Observable result |
| --- | --- |
| CST and AST | A guarded condition preserves the pattern and guard. A postfix return becomes a single-action conditional. Parenthesized tests parse unambiguously. |
| Resolution and typing | Reject user variants without qualification, including a user-defined `Some`, incorrect arity, non-Boolean guards and names escaping into `else`. |
| Binding restrictions | Reject negative, compound, postfix and `guarantee` bindings. Reject conditional declarations. |
| Flow facts | Eliminating two of three tags and contradicting the last fails with E0418. A saved test retains its path relationship. Replacing a tag invalidates previous evidence. |
| Permission and ownership | Guard mutation and mutation of an originally read payload fail with E0501. Replacing a masked source fails. |
| Native execution | Failed guard, successful mutation, wildcard, scalar and aggregate restitution, cleanup, loop re-entry and skipped action arguments all preserve expected results. |
| Standard variants | A nested `Some(Ok(x))` guard runs once across success, inner mismatch and outer mismatch. A loop source runs once per test, including the last failed guard. |
| Suspension | A Babi task yields inside a guard and awaits a conditional update after the read phase ends. The restored payload contains 42. |

Run these from the repository root with a local native compiler.

```sh
cargo test --locked --lib enum_conditions
cargo test --locked --test diagnostics variant_
cargo test --locked --test backend enums::
cargo test --locked --test packages std_conditions_
(cd ide/vscode && npm test)
```

The two README tours share the executable `guarded-enum` example.
The [issue ledger](../ISSUES.md#whole-parameter-replacement-of-a-payload-bearing-enum)
records a separate cross-call replacement limitation reproducible with
plain `match`.

## Local verification

- `RUSTFLAGS=-Dwarnings cargo test --offline --locked --no-fail-fast`
  completed with 2,170 passes and no failures, including 202 backend and
  124 package tests. After factoring the CST terminator helper, the library,
  diagnostics, 28 enum backend tests and both new package clients also
  passed a focused rerun.
- `python3 scripts/check_readme.py` verified both tours against the same
  38 examples. The native compiler ran 32 programs and rejected six with
  their expected diagnostics. The ten checked programs in the language
  rules also met their expectations.
- All 11 VS Code tests passed, including the shared TextMate grammar test.
  No IDE was launched.
