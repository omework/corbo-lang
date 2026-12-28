# Reading process arguments

[Français](ARGUMENTS-fr.md) · [Implementation](../../stdlib/src/env/args.crb)

Call `std::env::args()` and handle its Result. Use `len()` to check the
index and `byte_len(index)` to plan the initialized output span. Then call
`read(index, output)`. The count is in bytes. An unavailable argument list,
invalid UTF-8, an invalid index and an insufficient buffer have distinct
`ArgsError` variants.

The [process client](../../stdlib/tests/process.crb) checks failed reads,
preservation of the output byte on failure and a one-byte argument. It also
samples [memory statistics](RUNTIME_METRICS.md).
