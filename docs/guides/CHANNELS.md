# Channels and mutexes

[Français](CHANNELS-fr.md) · [Channel](../../stdlib/src/sync/channel/channel.crb) · [Mutex](../../stdlib/src/sync/mutex.crb)

`Channel<i64>::open(2)` creates a bounded FIFO or returns a typed error.
Capacity zero is invalid. `endpoint()` creates an endpoint on the same
channel. `send(value)` reads the integer. The caller keeps its value even
when sending to a closed channel fails. After `close()`, `recv()` drains
the queued items in order before returning `Option::None`.

Channels currently carry integers. Use `std::sync::asyn::channel::Channel`
for asynchronous sends and receives.

Mutexes work with any `send T`. Create `let state = MutexState<T>::new(value);`
then `let mutex = state.mutex();`. The original owner regains the value
when the state ends. `mutex.clone()` creates a peer with the same lock.
Use `std::sync::MutexState` with `mutex.lock()` or `std::sync::asyn::MutexState`
with `mutex.lock().await`. Call methods on the guard or temporarily
acquire its target with `let item := guard.deref();`. Returning the item
precedes guard cleanup and unlocking.

[Synchronous cases](../../stdlib/tests/sync.crb) · [Async cases](../../stdlib/tests/async_sync.crb) · [Worker communication](../../stdlib/tests/thread_sync.crb)
