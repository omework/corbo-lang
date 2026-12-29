# Channels and mutexes

[Français](CHANNELS-fr.md) · [Channel](../../stdlib/src/sync/channel/channel.crb) · [Mutex](../../stdlib/src/sync/mutex.crb)

`Channel<i64>::open(2)` creates a bounded FIFO or returns a typed error.
Capacity zero is invalid. `endpoint()` creates an endpoint on the same
channel. `send(value)` reads the integer. The caller keeps its value even
when sending to a closed channel fails. After `close()`, `recv()` drains
the queued items in order before returning `Option::None`.

Use `std::sync::Mutex` for blocking access. A call to `mutex.clone()`
shares the protected integer. Call `get()` and `set(value)` on the scoped
guard returned by `lock()`. Guard cleanup releases the lock.

Import `std::sync::asyn::channel::Channel` for async sends and receives.
Channel and mutex payloads are currently limited to integers. The async
mutex is a separate type, `std::sync::asyn::Mutex`. Use `mutex.lock().await`
in an async body. For synchronous access use the blocking mutex. Keep the
guard inside the receiving block and release it before the mutex ends.

[Synchronous cases](../../stdlib/tests/sync.crb) · [Async cases](../../stdlib/tests/async_sync.crb) · [Worker communication](../../stdlib/tests/thread_sync.crb)
