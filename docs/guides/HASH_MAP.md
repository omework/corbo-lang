# HashMap

[Français](HASH_MAP-fr.md) · [Implementation](../../stdlib/src/collections/map.crb)

Import `std::collections::HashMap`. A key must provide the following two
methods under the ordinary type constraint.

```corbo
fn eq(self: read, other: read Self) bool;
fn hash(self: read) usize;
```

Equal keys must produce the same hash. The [primitive extensions](../../stdlib/src/primitives)
supply these methods for supported built-in keys. A custom type supplies its own
methods. The value parameter currently accepts integer types, `bool`, `f32` and `f64`.

`insert` acquires both inputs with `retain`. Replacing an equal key updates the
stored value and leaves the entry count unchanged. `get` reads its key and
returns `Option<V>`. The [collision client](../../stdlib/tests/map.crb) inserts
1 and 65, replaces the value for 1, and looks up a missing key. See also
[custom keys](../../stdlib/tests/map_key.crb) and a [missing method](../../stdlib/tests/negative/map_missing_hash.crb).
