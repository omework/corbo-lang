# Conditional initialization verification

[Assignment rules](../../specs/ASSIGNMENT_OPERATORS_REVISION.md#31-conditional-initialization)
and [compiler flow](../stages/36-assignment-operators.md#conditional-bindings)
define how the selected payload reaches a new binding.

## What to check

| Source | Expected behavior |
| --- | --- |
| `if let x = make()` with a fresh success | The local takes the produced payload. |
| `if let x := make()` with a fresh success | E0405, because a temporary cannot be restored to an anonymous result. |
| `if let x := select(saved)` returning an existing enum | Updating the stored scalar survives restitution and a second selection. |
| `if let x := forward(item)` | A forwarded acquisition works. An independent success or a fresh inner argument fails. |
| `while let x := cursor.next()` over struct items | An item can be updated. `continue` and `break` end its acquisition. |
| `while let x = cursor.next()` | Ordinary initialization preserves existing obligations. Exhaustion takes the failure edge. |
| Either operator with an acquired input | Access through the masked input fails with E0402. The source is usable after the binding ends and in `else`. |
| `:=` followed by retention or a write through read-only storage | E0404 or E0501 respectively. |
| `+=` in either condition | E0102 at the unsupported operator. |

The [native tests](../../tests/packages.rs) build Corbo clients against this
checkout's std. Successful clients return 42. The cleanup client must also
print exactly `CC` for two array elements. The [ownership test](../../compiler/src/ownership/analysis/interfaces.rs)
checks the matching call and assignment records and verifies that a failed
origin proof leaves the program without published ownership results.

## Reproduce

```sh
cargo test --locked --lib let_conditions
cargo test --locked --lib conditional_acquisition
cargo test --locked --test packages scoped_handles::iteration
cargo test --locked --test backend -- enums:: prepared_rhs_mutations
```

## Verification results

The full debug suite passed 2,129 tests with warnings treated as errors.
A subsequent library run included one additional ownership publication
test and passed all 1,765 tests. The final targeted runs also passed all
14 iteration clients and 24 backend enum and assignment tests. Across
the runs, 2,130 distinct tests passed with no failures or ignored tests.
The example in stage 36 compiled and returned 42.
