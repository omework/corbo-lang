# Stage 120 — Iterator mapping and stored callback inference

An iterator supplies the input type. The mapper supplies the output type.
For example, both calls produce Boolean items when the input is `i64`.

```corbo
let a = first.map(|item: i64| { item == 2 });
let b = second.map<bool>(|item: i64| { item == 2 });
```

In the second call, `bool` constrains the result of the closure. An
incompatible result fails at the call even if nobody calls `next()`.
The mapper runs only when the iterator advances.

## How the compiler connects the types

The [std declarations](../../stdlib/src/iter/iter.crb) use the existing
grammar for generic methods. The type parameters on `map` are ordered
with output `U` first and callable `G` second. An instance method may
specify a prefix of its declared generic arguments. Callable resolution
checks the supplied arguments and keeps the remaining binders open.
Free functions retain the existing explicit arity rule.

The method constructs a `Map<V,U,Previous,G>`. In its own declaration the
holder calls these positions `V,X,T,F`. The implementation of `next`
expresses the connection using ordinary typed locals.

```corbo
let item: V = self.previous.next()?;
let mapped: X = self.mapper(item);
return Option::Some(mapped);
```

1. [Callable resolution](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/callable_resolver.rs) reads the saved
   types of the callee, inputs and result of a callback call. If all are
   direct generic parameters of the enclosing struct, it saves their
   positions in `CallableTable`, keyed by the struct's symbol. Here the
   callable at position 3 takes position 0 and produces position 1.
2. [Call typing](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/execution.rs) gives each invocation fresh
   slots. When a generic factory returns this holder with the callback
   and output as its own type parameters, it connects the saved positions
   to those slots. The actual callable type retains its declaration,
   parameter contracts and captures.
3. [Callback constraints](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/types/demands.rs) wait for the callable
   interface when an inner call supplies it. Once available, the shared
   inference graph equates its inputs and output with those slots before
   numeric defaults. For example, an explicit `u8` can type the literal
   `42`. A Boolean comparison cannot satisfy that same constraint.
4. The resulting `CallTyping` carries the specialized result and
   substitution. Ordinary body typing still checks the concrete application.
   Ownership, placement, constant evaluation and native lowering use the
   same typed calls and declarations as other generic methods.

This inference uses concrete synchronous callable interfaces. An unrelated
result parameter with no determining equation remains an inference error.
There is no lookup by iterator, method or field spelling. The mechanism
does not infer an omitted function return declaration.

## Ownership and checks

`Iter`, `Filter`, `Map` and `Reduce` retain the predecessor and the mapper.
For captured state, `map_scoped(Handle::new(callback))` retains the handle.
The scoped adapter invokes the original closure through its typed temporary
acquisition. Existing scope and restitution requirements still apply.

```sh
cargo test --lib stored_callback
cargo build
python3 stdlib/tests/run.py iter_map iter_capture iter iter_owned
```

The [type tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/call_typer/tests.rs) use a separate generic
holder with reordered parameters, independent calls, a nested call and
conflicting types. The [native test](../../stdlib/tests/iter_map.crb)
checks inferred and explicit Boolean results, chaining, early termination
and mapping after reduction. The runner also requires a diagnostic for
the [wrong output](../../stdlib/tests/negative/iter_map_output.crb).
