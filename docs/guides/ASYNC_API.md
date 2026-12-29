# Local Futures, Babi and threads

[Français](ASYNC_API-fr.md) · [Babi](../../stdlib/src/babi/launch.crb) · [Threads](../../stdlib/src/thread/worker.crb)

Calling an async function acquires its inputs immediately. Its body starts
when first driven. A suspension keeps the live scopes intact. Use `.await`
inside an async body. A consuming wait restores inputs except for obligations
the result still carries.

A Future has no `join()` method. If a function needs an async result, make
the function async and await the call. Repeat this for its callers up to
the synchronous entry point. There, launch the outer task through Babi
and join the returned handle.

```corbo
use std::babi;

async fn task() i64 {
    yield;
    return 40;
}

async fn application() i64 {
    let value = task().await;
    return value + 2;
}

fn main() i64 {
    let worker = babi::spawn(application());
    return worker.join();
}
```

| Intent | Operation |
| --- | --- |
| Drive a local Future in an async body | `task().await` |
| Schedule transferable async work | `babi::spawn(task())` |
| Offload a blocking operation | `let pending = babi::spawn_blocking(...);` then `pending.await` |
| Run a callable on a dedicated OS thread | `thread::spawn(work)` |

Babi starts on demand. A program can explicitly call `babi::start()` and
`babi::shutdown()`. Select a provider at the launch site. Multiple providers
can coexist. The [provider example](../../stdlib/tests/providers.crb) shows a
queue for a yielding job. Its native polling and wakeup details stay inside
the provider.

A local Future may hold non-send state. Launch requires retained, transferable
work and a transferable output. The wait yields the declared result type.
Launch failure is fatal. A spawned handle must finish before destruction.
Without an explicit wait, cleanup waits and destroys the unused result,
including an error. This also applies at the end of `main`. Signal long-running
work to stop before leaving its scope. A local Future that has never been
driven remains lazy. See [execution and cleanup](../stages/121-async-execution.md).

[Async example](../../stdlib/tests/babi.crb) · [Threads](../../stdlib/tests/thread_spawn.crb) ·
[Implicit completion](../../stdlib/tests/babi_required.crb) · [Channels](CHANNELS.md)
