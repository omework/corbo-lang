# Installing an interval in a field violates CORE-07

Run `target/debug/corboc-rs check docs/reproducers/std-string-range/descriptor.crb`.
The assignment to `part.buffer.bytes` must fail with CORE-07. It would leave a
temporary possession inside an ordinary stored field.

[Stage 118](../../stages/118-narrow.md) describes the checked replacement.
The [native client](../../../stdlib/tests/string_range.crb) compares the
original and selected backing addresses. Run `python3 stdlib/tests/run.py string_range`
after building the compiler to include ownership and UTF-8 rejection tests.
