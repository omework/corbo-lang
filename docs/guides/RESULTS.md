# Results, optional values and early exits

[Français](RESULTS-fr.md) · [Result](../../stdlib/src/result.crb) · [Option](../../stdlib/src/option.crb)

Import `std::{Result,Option}` when naming the types. Expressions can use
`Ok`, `Err`, `Some` and `None` directly when a local declaration does not
take precedence. See [standard variants](../stages/10-symbol-resolution.md#standard-variants).

An operation that can fail without returning
data can use `Result<(),E>` with `Result::Ok(())`. Use `Option<T>` for
an expected absence. For example, HTTP clean EOF is `Result::Ok(Option::None)`.

`?` propagates a compatible failure to the enclosing callable. Handle a
different error type explicitly. The automatic error absorption proposal
is deferred. At a program boundary, `?.return(1)` exits with status 1 on
failure and supplies the success value otherwise.

```corbo
let start = Instant::now()?.return(1);
let elapsed = start.elapsed()?.return(3);
```

The [timer client](../../stdlib/tests/async_timer.crb) applies this pattern
to a Future as well. `match` handles outcomes separately, as shown in the
[HTTP client](../../stdlib/tests/http_outcomes.crb). Early returns still run
cleanup and restitution.
