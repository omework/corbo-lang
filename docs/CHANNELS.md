# Channels and mutexes

[Français](CHANNELS-fr.md) · [Channel](../stdlib/src/sync/channel/channel.crb) · [Mutex](../stdlib/src/sync/mutex.crb)

`Channel<i64>::open(2)` creates a bounded FIFO or returns a typed error.
Capacity zero is invalid. `endpoint()` creates an endpoint on the same
channel. `send(value)` reads the integer. The caller keeps its value even
when sending to a closed channel fails. After `close()`, `recv()` drains
the queued items in order before returning `Option::None`.

A mutex guard holds access until cleanup. Use `get()` and `set(value)`
inside the guard's scope. Both channel and mutex payloads are currently
limited to integers. Async acquisition and channel operations are available
under `std::sync::asyn`.

[Synchronous cases](../stdlib/tests/sync.crb) · [Async cases](../stdlib/tests/async_sync.crb) · [Worker communication](../stdlib/tests/thread_sync.crb)
