# Iterating over an existing value

[Implementation](../../stdlib/src/iter/iter.crb) · [Complete Counter](../../stdlib/tests/iter_map.crb)

A source exposes `next(self) Option<V>`. The adapter takes a scoped Handle
to the source. Its cursor advances the original object. This fragment uses
the example Counter that yields 1, then 2.

```corbo
let source = Counter::new();
{
    let it = iter<i64,Counter>(Handle::new(source));
    let flags = it.map(|item: i64| { item == 2 });
    let first = flags.next();
}
```

Here `first` is `Option::Some(false)`. Ending the adapter restores `source`
at its new position. The result type of `map` is inferred from the callback.
`it.map<bool>(...)` states it explicitly. An incompatible
[declared output](../../stdlib/tests/negative/iter_map_output.crb) fails typing.

Use `filter` to keep matching items, `reduce` to combine them and `collect`
with a destination that accepts the items. `map_scoped` accepts a Handle
to a callback. See [captured state](../../stdlib/tests/iter_capture.crb) and
[owned items](../../stdlib/tests/iter_owned.crb).
