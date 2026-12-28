# Constructing and reusing collection items

[Library](../../stdlib/README.md) · [Storage model](CURRENT_MODEL.md) · [Hash maps](HASH_MAP.md)

## Vector

`Vector<T>` owns the items in a growing region. `len()` counts initialized
items. `capacity()` counts the slots authorized by the creation-time budget.
The following fragment uses a 1 KiB region for bytes.

```corbo
#(stack_region:max_size=1K) {
    let bytes = Vector<u8>::new();
    bytes.push(65);
    bytes.push(66);
    let remaining = bytes.drop_last();
}
```

Inside the block, `remaining` is 1. The vector descriptor belongs to the
scope and its payload has separate bounds. The [implementation](../../stdlib/src/collections.crb)
uses `storage<T>(data)`. The system-only `offset()` returns a byte offset.
`push` is an alias for construction at that position. For a scalar, insertion
copies the scalar. For an object, pass the arguments to its constructor.
A counter with `new(n: read i64)` can be constructed with `items.push(40)`.

Check capacity before adding an item if you need a recoverable full condition.
Construction beyond the reserved capacity is fatal. Call `drop_last()` only
on a nonempty collection after ending conflicting acquisitions. It destroys
the item and returns the new length. To preserve an object, call its explicit
`clone()` while you have access. See [cleanup order](../../stdlib/tests/vector_cleanup.crb)
and [conflicting access](../../stdlib/tests/negative/drop_last_alias.crb).

## Pool

A [Pool](../../stdlib/src/collections/pool.crb) keeps its initialized items alive
between uses. `next_slot()` reports the next index or `PoolError::Full`.
`insert` constructs an item at the next slot.

```corbo
let pool = Pool<Counter>::new();
pool.insert(40);
{
    let counter = pool.get(0);
    counter.bump();
}
let again = pool.get(0);
```

`again.value()` returns 41 for the [example Counter](../../stdlib/tests/pool.crb).
The scoped `A<T>` restores access to the slot when it ends. Only clearing
or destroying the pool destroys stored items. Distinct slots can be active
at once when the compiler can prove the indices differ. An overlapping
[second acquisition](../../stdlib/tests/negative/pool_conflict.crb) is rejected.
