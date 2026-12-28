# Binary data and time

[Français](BINARY_AND_TIME_API-fr.md) · [Library guide](../../stdlib/README.md)

## Read and write initialized bytes

Choose a byte order in [std::encoding::binary](../../stdlib/src/encoding/binary/orders.crb).
Operations such as `read_u32` consume a readable byte selection and return
a typed Result. `write_u32` writes into an existing initialized span and
reports the number of bytes written. Reserving a region does not initialize
its contents. The [binary client](../reproducers/std-binary/client.crb) and
[empty-input case](../reproducers/std-binary/empty.crb) exercise both boundaries.

Hex and Base64 also use caller-provided output. Check the returned count
before reading it. [Base64](../../stdlib/tests/base64.crb) starts with three
input bytes and four initialized output bytes. See also the
[hex round trip](../reproducers/std-hex/client.crb).

## Measure an interval

`Duration::from_millis(5)` represents 5,000,000 nanoseconds. Conversions
use checked arithmetic. Obtain a monotonic `Instant` with `Instant::now()`
and handle the Result from `elapsed()`. Use `Timer::after(duration)` or
`Timer::at(deadline)` to wait for a deadline. The [timer](../../stdlib/src/time/timer.crb)
uses a read receiver for `wait()`. The [async client](../../stdlib/tests/async_timer.crb)
demonstrates waiting without a blocking call inside the async body.
