# Managed memory counters

[Français](RUNTIME_METRICS-fr.md) · [Implementation](../../stdlib/src/runtime/metrics/metrics.crb)

`std::runtime::metrics::memory_stats()` returns a `MemoryStats` value with
process-wide samples in bytes.

| Method | Meaning |
| --- | --- |
| `reserved()` | Virtual capacity reserved for managed storage |
| `committed()` | Memory backed by committed pages |
| `occupied()` | Initialized payload bytes counted by the runtime |

A sequence with a 64 KiB budget and three initialized bytes contributes
three payload bytes for its data. Its descriptor is separate. After cleanup, occupied bytes can fall while a
live boundary page or a positive [reclaim threshold](../stages/131-native-scopes.md#reclamation-during-execution)
keeps backing committed. The counters
include other live managed values and can change concurrently. They measure
different quantities from the OS process resident set. See the [process
example](../../stdlib/tests/process.crb) and [native implementation](../../stdlib/native/runtime/src/memory.cpp).
