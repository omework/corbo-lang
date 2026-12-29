# Caller-scoped construction of nested values

**Status — approved, to be challenged.** See [HANDLE.md](../../specs/HANDLE.md#returning-a-fresh-holder)
and [STD-075](../ISSUES.md#std-075--stringsplit-cannot-return-its-newly-constructed-handle).

## What the caller owns

When a function returns `scope T`, the first scope to receive the result
for use limits it. A fresh result used directly as a retained argument of
that result constructor may use the same limit. Apply the rule along the
direct chain of retained constructions. Every acquired target must still
outlive its holder. A return annotation must still account for each source.

```corbo
pub fn split(self: read, separator: read str) scope StringSplit
    from self.buffer.bytes {
    return StringSplit::new(
        Handle<[u8]>::new(self.buffer.bytes),
        SplitState::new(separator)
    );
}
```

The iterator takes its handle with `retain`. The handle temporarily
acquires the original bytes. Retaining the handle does not cancel that
acquisition. The iterator also retains a fresh scan state. That state
copies the separator from a read argument so a literal can be used.

```text
S0  text owns the bytes
└─ S1  let pieces = text.split(".")
   │   StringSplit                 limit S1
   │   └─ Handle<[u8]>             limit S1
   └─ S2  split executes both constructors and returns
```

Before this amendment the nested handle had limit S2, so the compiler
reported `ScopedEscape`. The amendment selects S1 at creation. It leaves
evaluation order, storage placement and the lifetime of the bytes unchanged.
Ending the iterator in S1 releases the handle and restores access to the
original bytes, including when iteration stops early.

## Direct field destination

The receiving object also supplies the destination for a fresh call
assigned directly to `self.field` in its constructor. This extends the
same rule through nested constructors. A sibling target must already
exist and travel with its descriptor. An external target remains bound
to its own owner through the declared source. See
[the precise field rule](../../specs/HANDLE.md#direct-construction-into-a-field).

## Where propagation stops

```corbo
let handle = Handle<[u8]>::new(self.buffer.bytes);
return StringSplit::new(handle, SplitState::new(separator));
```

This version must still fail. The local already has a creation limit.
Passing it with `retain` cannot change that limit. The same restriction
applies to a named handle obtained from a factory. A direct call such as
`return Parts::new(wrap(self.bytes));` forwards the destination when
`wrap` declares a scoped result. A local target or an ordinary non-retained
argument gains no extra lifetime.

## Points to challenge

- Is the distinction between an inline constructor and a named local clear
  enough to keep? In particular, extracting the argument into a local can
  change whether a program compiles.
- Can a diagnostic identify which construction imposed the shorter limit
  and show the safe direct form when the target outlives the result?

[Stage 119](../stages/119-string-split.md) records the implementation
and executable checks for both forms. The design remains open to review.
