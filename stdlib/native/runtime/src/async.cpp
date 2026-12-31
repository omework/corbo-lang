#include "internal.hpp"
#include <corbo/boot.hpp>
#include <system_error>

namespace {
enum class Mode { Created, Worker, Blocking, Local, Child, Custom, Thread };
static_assert(sizeof(CorboFutureDescriptor) == sizeof(void *));
struct Task : std::enable_shared_from_this<Task> {
  CorboRuntime *runtime;
  const CorboFutureDefinition *definition;
  CorboEnqueue enqueue = nullptr;
  void *provider = nullptr;
  uint64_t id;
  CorboStack *frame_stack;
  CorboAddress frame;
  // Legacy native embedders supply callbacks by value.
  CorboFutureDefinition embedded{};
  CorboTaskOptions options;
  CorboStack *workspace = nullptr;
  Mode mode = Mode::Created;
  CorboWaker root{};
  // Explicit OS threads belong to their consuming handle. They never enter
  // a scheduler queue, including when a replacement scheduler is installed.
  std::thread thread;
  bool offloaded = false, offload_next = false;
  // The planner selected the storage before the frame was constructed.
  std::vector<CorboStack *> segments;
  bool bound = false;
  bool handle = true, running = false, queued = false, notified = false,
       done = false, failed = false, cleaning = false;
  std::vector<CorboWaker> waiters;
};
thread_local CorboRuntime *inside_hook = nullptr;
thread_local CorboRuntime *poll_worker = nullptr;
} // namespace
struct CorboRuntime {
  std::mutex lock, hook_lock;
  std::condition_variable ready;
  CorboRuntimeConfig config;
  std::thread::id startup = std::this_thread::get_id();
  std::unordered_map<uint64_t, std::shared_ptr<Task>> tasks;
  std::deque<CorboFutureDescriptor> queue;
  bool babi_stopping = false;
  std::vector<std::thread> workers, custom_workers;
  std::vector<std::pair<std::weak_ptr<Task>, std::thread>> blocking;
  CorboScheduler scheduler{};
  void *scheduler_state = nullptr;
  uint64_t active = 0, disposing = 0;
  bool custom = false, started = false, stopping = false;
};
namespace {
using namespace corbo;
std::shared_ptr<Task> lookup(CorboTask h) {
  if (!h.runtime)
    fail("null task runtime");
  std::lock_guard<std::mutex> guard(h.runtime->lock);
  auto it = h.runtime->tasks.find(h.id);
  if (it == h.runtime->tasks.end())
    fail("stale task handle");
  return it->second;
}
CorboTask handle(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  return {r, t->id};
}
CorboContext context(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  return {handle(r, t), t->mode == Mode::Child ? t->root : handle(r, t),
          t->workspace, t->frame_stack, t->frame};
}
uint32_t hook(CorboRuntime *r, const std::function<uint32_t()> &fn) {
  if (inside_hook == r)
    fail("recursive scheduler hook");
  std::lock_guard<std::mutex> guard(r->hook_lock);
  inside_hook = r;
  uint32_t result;
  try {
    result = fn();
  } catch (...) {
    fail("scheduler hook threw an exception");
  }
  inside_hook = nullptr;
  return result;
}
void notify_custom(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  if (t->enqueue) {
    if (!t->enqueue(t->provider, {t.get()}))
      fail("provider rejected ready future");
    return;
  }
  hook(r, [&] {
    r->scheduler.wake(r->scheduler_state, handle(r, t));
    return 1u;
  });
}
void cleanup(CorboRuntime *r, const std::shared_ptr<Task> &t,
             CorboDropReason reason) {
  auto ctx = context(r, t);
  try {
    corbo::detail::Workspace active(ctx);
    t->definition->callbacks.drop(pointer(t->frame_stack, t->frame), &ctx, reason);
  } catch (...) {
    fail("task destructor threw an exception");
  }
  if (t->workspace)
    corbo_stack_close(t->workspace);
  corbo_address_unpin(t->frame_stack, t->frame);
  if (t->options.release_frame)
    corbo_stack_release(t->frame_stack, t->frame);
  for (auto *s : t->segments) release_segment(s);
  {
    std::lock_guard<std::mutex> guard(r->lock);
    r->tasks.erase(t->id);
    --r->disposing;
    r->ready.notify_all();
  }
}
void queue(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  if (t->queued || t->running || t->done)
    return;
  t->queued = true;
  r->queue.push_back({t.get()});
  r->ready.notify_all();
}
CorboPoll poll(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  if (inside_hook == r)
    fail("poll inside scheduler hook");
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (t->done)
      return CORBO_READY;
    if (t->running || t->cleaning)
      fail("concurrent task poll");
    t->running = true;
    t->queued = false;
    t->notified = false;
  }
  if (!t->workspace)
    t->workspace = corbo_stack_open(r->config.datastack_capacity);
  auto ctx = context(r, t);
  CorboPoll result;
  try {
    corbo::detail::Workspace active(ctx);
    result = t->definition->callbacks.poll(pointer(t->frame_stack, t->frame), &ctx);
  } catch (...) {
    fail("task poll threw an exception");
  }
  if (result != CORBO_PENDING && result != CORBO_YIELD && result != CORBO_READY)
    fail("invalid poll result");
  bool dispose = false, custom_wake = false;
  std::vector<CorboWaker> waiters;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    t->running = false;
    if (result == CORBO_READY) {
      t->done = true;
      --r->active;
      waiters.swap(t->waiters);
      if (!t->handle) {
        t->cleaning = true;
        ++r->disposing;
        dispose = true;
      }
    } else if (result == CORBO_YIELD || t->notified) {
      if (t->mode == Mode::Worker)
        queue(r, t);
      else if (t->mode == Mode::Custom && !t->queued) {
        t->queued = true;
        custom_wake = true;
      }
    }
    r->ready.notify_all();
  }
  for (auto w : waiters)
    corbo_wake(w);
  if (custom_wake)
    notify_custom(r, t);
  if (dispose)
    cleanup(r, t, CORBO_DROP_ABANDONED);
  return result;
}
// A worker can consume a nested handle from a synchronous helper or
// cleanup. Leave queued work runnable even with just one poll worker.
// A foreign scheduler retains exclusive control of its own queue.
template<class Ready>
void wait_until(CorboRuntime *r, std::unique_lock<std::mutex>& guard, Ready ready) {
  while (!ready()) {
    if (poll_worker != r || r->queue.empty()) {
      r->ready.wait(guard);
      continue;
    }
    auto next = r->queue.front();
    r->queue.pop_front();
    guard.unlock();
    corbo_future_poll(next);
    guard.lock();
  }
}

void worker(CorboRuntime *r) noexcept try {
  poll_worker = r;
  for (;;) {
    CorboFutureDescriptor next;
    {
      std::unique_lock<std::mutex> guard(r->lock);
      r->ready.wait(guard, [&] { return r->stopping || r->babi_stopping || !r->queue.empty(); });
      if ((r->stopping || r->babi_stopping) && r->queue.empty())
        return;
      next = r->queue.front();
      r->queue.pop_front();
    }
    corbo_future_poll(next);
  }
} catch (...) {
  corbo::fail("native worker exception");
}
// Called with the runtime lock held. Lazy and explicit startup share
// one pool. Providers submitting to their own queues never enter it.
void start_workers(CorboRuntime *r) {
  if (r->stopping || r->babi_stopping) fail("Babi stopped");
  if (!r->workers.empty()) return;
  r->started = true;
  for (uint32_t n = 0; n < r->config.worker_count; ++n) {
    try {
      r->workers.emplace_back(worker, r);
    } catch (const std::system_error &) {
      fail("Babi worker creation failed");
    }
  }
}

void dedicated(CorboRuntime *r, std::shared_ptr<Task> t) noexcept try {
  for (;;) {
    auto result = poll(r, t);
    if (result == CORBO_READY)
      return;
    if (result == CORBO_YIELD) {
      std::this_thread::yield();
      continue;
    }
    std::unique_lock<std::mutex> guard(r->lock);
    wait_until(r, guard, [&] { return t->notified || t->done; });
  }
} catch (...) {
  corbo::fail("native worker exception");
}
void start(CorboRuntime *r, const std::shared_ptr<Task> &t,
           Mode mode) { // lock held
  if (r->stopping || t->mode != Mode::Created || !t->handle)
    fail("task launched twice or runtime stopping");
  if (mode != Mode::Thread) r->started = true;
  t->mode = mode;
  ++r->active;
}
void launch_failed(CorboRuntime *r, const std::shared_ptr<Task> &t) {
  std::vector<CorboWaker> waiters;
  bool dispose = false;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    t->failed = true;
    t->done = true;
    t->queued = false;
    --r->active;
    waiters.swap(t->waiters);
    if (!t->handle) {
      t->cleaning = true;
      ++r->disposing;
      dispose = true;
    }
    r->ready.notify_all();
  }
  for (auto w : waiters)
    corbo_wake(w);
  if (dispose)
    cleanup(r, t, CORBO_DROP_LAUNCH_FAILED);
}
} // namespace
extern "C" CorboRuntime *corbo_runtime_open(CorboRuntimeConfig config) noexcept
    try {
  if (config.abi_version != CORBO_RUNTIME_ABI_VERSION)
    corbo::fail("runtime ABI version mismatch");
  if (!config.worker_count)
    config.worker_count = std::max(1u, std::thread::hardware_concurrency());
  auto r = new CorboRuntime{};
  r->config = config;
  return r;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_runtime_set_scheduler(CorboRuntime *r,
                                            CorboScheduler scheduler,
                                            void *state) noexcept try {
  std::lock_guard<std::mutex> guard(r->lock);
  if (std::this_thread::get_id() != r->startup || r->started || r->custom)
    corbo::fail("scheduler must be installed once at startup");
  if (!scheduler.spawn || !scheduler.spawn_blocking || !scheduler.wake ||
      !scheduler.stop)
    corbo::fail("incomplete scheduler interface");
  r->scheduler = scheduler;
  r->scheduler_state = state;
  r->custom = true;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_runtime_start_worker(CorboRuntime *r,
                                               CorboWorkerFn entry,
                                               void *state) noexcept try {
  if (!r || !entry)
    corbo::fail("invalid scheduler worker");
  std::lock_guard<std::mutex> guard(r->lock);
  if (!r->custom || r->stopping)
    corbo::fail("custom worker outside scheduler lifetime");
  try {
    r->custom_workers.emplace_back([=] {
      try {
        entry(state);
      } catch (...) {
        corbo::fail("custom worker threw an exception");
      }
    });
  } catch (const std::system_error &) {
    return 0;
  }
  return 1;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_babi_start(CorboRuntime *r) noexcept try {
  std::lock_guard<std::mutex> guard(r->lock);
  start_workers(r);
  if (r->workers.empty()) corbo::fail("Babi worker creation failed");
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_babi_shutdown(CorboRuntime *r) noexcept try {
  std::vector<std::thread> workers;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    for (auto &entry : r->tasks) {
      auto &t = *entry.second;
      if ((t.mode == Mode::Worker || (t.mode == Mode::Blocking && t.bound)) && !t.done)
        corbo::fail("Babi shutdown with active work");
    }
    r->babi_stopping = true;
    workers.swap(r->workers);
    r->ready.notify_all();
  }
  for (auto &w : workers) w.join();
} catch (...) {
  corbo::fail("native runtime exception");
}

static CorboTask create(CorboRuntime *r, CorboStack *s, CorboAddress frame,
                        CorboTaskCallbacks callbacks, CorboTaskOptions options,
                        const CorboFutureDefinition *definition) noexcept try {
  if (!r || !callbacks.poll || !callbacks.take || !callbacks.drop ||
      options.is_send > 1 || options.release_frame > 1)
    corbo::fail("invalid task descriptor");
  corbo_address_pin(s, frame);
  auto t = std::make_shared<Task>();
  t->id = corbo::identity();
  t->frame_stack = s;
  if (definition) corbo::retain_segment(s, t->segments);
  t->frame = frame;
  t->runtime = r;
  if (!definition) {
    t->embedded = {"native", callbacks};
    definition = &t->embedded;
  }
  t->definition = definition;
  t->options = options;
  std::lock_guard<std::mutex> guard(r->lock);
  if (r->stopping)
    corbo::fail("task creation during shutdown");
  r->tasks.emplace(t->id, t);
  return {r, t->id};
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboTask corbo_future_create(CorboRuntime *r, CorboStack *s,
    CorboAddress frame, const CorboFutureDefinition *definition,
    CorboTaskOptions options) noexcept {
  if (!definition || !definition->name) corbo::fail("missing future definition");
  return create(r, s, frame, definition->callbacks, options, definition);
}
extern "C" CorboTask corbo_task_create(CorboRuntime *r, CorboStack *s,
    CorboAddress frame, CorboTaskCallbacks callbacks, CorboTaskOptions options) noexcept {
  return create(r, s, frame, callbacks, options, nullptr);
}
extern "C" void corbo_future_attach(CorboTask h, CorboStack *s) noexcept try {
  auto t = lookup(h);
  std::lock_guard<std::mutex> guard(h.runtime->lock);
  if (t->mode != Mode::Created) corbo::fail("late future attachment");
  corbo::retain_segment(s, t->segments);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_future_submit(CorboTask h, void *provider,
                                     CorboEnqueue enqueue) noexcept try {
  auto t = lookup(h);
  if (!enqueue || !t->options.is_send) corbo::fail("invalid provider submission");
  {
    std::lock_guard<std::mutex> guard(h.runtime->lock);
    start(h.runtime, t, Mode::Custom);
    t->provider = provider;
    t->enqueue = enqueue;
    t->queued = t->bound = true;
  }
  if (!enqueue(provider, {t.get()})) corbo::fail("provider rejected future");
} catch (...) {
  corbo::fail("native provider exception");
}
extern "C" const char *corbo_future_name(CorboFutureDescriptor d) noexcept {
  return static_cast<Task *>(d.execution)->definition->name;
}
extern "C" CorboPoll corbo_future_poll(CorboFutureDescriptor d) noexcept try {
  // The runtime holds a strong reference until completion even if the
  // application discarded its handle. Pin the record through this poll.
  auto t = static_cast<Task *>(d.execution)->shared_from_this();
  return poll(t->runtime, t);
} catch (...) {
  corbo::fail("native provider exception");
}
extern "C" uint32_t corbo_thread_spawn(CorboTask h) noexcept try {
  auto r = h.runtime;
  auto t = lookup(h);
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (!t->options.is_send) corbo::fail("non-send thread action");
    start(r, t, Mode::Thread);
    t->bound = true;
    try {
      t->thread = std::thread(dedicated, r, t);
      return 1;
    } catch (const std::system_error &) {
      // Publish failure outside the lock, just like scheduler rejection.
    }
  }
  launch_failed(r, t);
  return 0;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_spawn_bound(CorboTask h, uint32_t blocking) noexcept try {
  auto t = lookup(h);
  {
    std::lock_guard<std::mutex> guard(h.runtime->lock);
    if (t->mode != Mode::Created || t->bound)
      corbo::fail("launch requires a fresh task");
    if (h.runtime->babi_stopping) corbo::fail("Babi stopped");
    t->bound = true;
  }
  return blocking ? corbo_task_spawn_blocking(h) : corbo_task_spawn(h);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_spawn(CorboTask h) noexcept try {
  auto r = h.runtime;
  auto t = lookup(h);
  bool custom, failed = false;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (!t->options.is_send)
      corbo::fail("non-send task dispatched to workers");
    custom = r->custom && !t->bound;
    start(r, t, custom ? Mode::Custom : Mode::Worker);
    if (custom)
      t->queued = true;
    else {
      start_workers(r);
      failed = r->workers.empty();
      if (!failed)
        queue(r, t);
    }
  }
  if (custom)
    failed =
        !hook(r, [&] { return r->scheduler.spawn(r->scheduler_state, h); });
  if (failed)
    launch_failed(r, t);
  return !failed;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_spawn_blocking(CorboTask h) noexcept try {
  auto r = h.runtime;
  auto t = lookup(h);
  bool custom, failed = false;
  std::vector<std::thread> finished;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (!t->options.is_send)
      corbo::fail("non-send task dispatched to blocking worker");
    custom = r->custom && !t->bound;
    start(r, t, custom ? Mode::Custom : Mode::Blocking);
    if (custom)
      t->queued = true;
    else {
      try {
        // The worker keeps a strong task reference through its last poll.
        // Reap retired threads on the next launch, outside the scheduler lock.
        auto& pool = r->blocking;
        pool.erase(std::remove_if(pool.begin(), pool.end(), [&](auto& worker) {
          if (!worker.first.expired()) return false;
          finished.push_back(std::move(worker.second));
          return true;
        }), pool.end());
        pool.emplace_back(t, std::thread(dedicated, r, t));
      } catch (const std::system_error &) {
        failed = true;
      }
    }
  }
  for (auto& thread : finished) thread.join();
  if (custom)
    failed = !hook(
        r, [&] { return r->scheduler.spawn_blocking(r->scheduler_state, h); });
  if (failed)
    launch_failed(r, t);
  return !failed;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_wake(CorboWaker h) noexcept try {
  if (!h.runtime)
    return;
  auto r = h.runtime;
  std::shared_ptr<Task> t;
  bool custom = false;
  CorboWaker forward{};
  {
    std::lock_guard<std::mutex> guard(r->lock);
    auto it = r->tasks.find(h.id);
    if (it == r->tasks.end())
      return;
    t = it->second;
    if (t->done || t->cleaning)
      return;
    t->notified = true;
    if (t->mode == Mode::Worker)
      queue(r, t);
    else if (t->mode == Mode::Custom && !t->running && !t->queued) {
      t->queued = true;
      custom = true;
    } else if (t->mode == Mode::Child)
      forward = t->root;
    r->ready.notify_all();
  }
  if (custom)
    notify_custom(r, t);
  if (forward.runtime)
    corbo_wake(forward);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboPoll corbo_task_poll(CorboTask h) noexcept try {
  auto t = lookup(h);
  {
    std::lock_guard<std::mutex> guard(h.runtime->lock);
    if (t->mode != Mode::Custom)
      corbo::fail("external poll requires custom scheduler");
  }
  return poll(h.runtime, t);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_offload_next(CorboContext *ctx) noexcept try {
  if (!ctx) corbo::fail("missing offload context");
  auto t = lookup(ctx->task);
  std::lock_guard<std::mutex> guard(ctx->task.runtime->lock);
  if (!t->running || t->offload_next)
    corbo::fail("offload requires an active poll");
  t->offload_next = true;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboPoll corbo_task_poll_child(CorboTask h,
                                           CorboContext *parent) noexcept try {
  if (!parent || parent->waker.runtime != h.runtime || parent->task.id == h.id)
    corbo::fail("invalid child polling context");
  auto t = lookup(h);
  auto r = h.runtime;
  auto caller = lookup(parent->task);
  bool launch = false, launched = false;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    launched = t->bound;
    if (caller->offload_next) {
      if (t->mode != Mode::Created || !t->options.is_send)
        corbo::fail("offload requires a fresh send child");
      caller->offload_next = false;
      t->offloaded = true;
      launch = true;
    }
  }
  if (launched)
    return corbo_task_wait(h, parent) ? CORBO_READY : CORBO_PENDING;
  if (launch && !corbo_task_spawn_blocking(h))
    corbo::fail("blocking child launch failed");
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (t->offloaded) {
      if (t->root.id && t->root.id != parent->waker.id)
        corbo::fail("offloaded child belongs to another parent");
      t->root = parent->waker;
      if (t->done) return CORBO_READY;
      // Registration and completion share the runtime lock. A completion
      // between the poll and suspension is retained by the root waker.
      if (t->waiters.empty()) t->waiters.push_back(parent->waker);
      return CORBO_PENDING;
    }
    if (t->mode == Mode::Created) {
      start(r, t, Mode::Child);
      t->root = parent->waker;
    } else if (t->mode != Mode::Child || t->root.id != parent->waker.id)
      corbo::fail("child belongs to another polling root");
  }
  auto result = poll(r, t);
  if (result == CORBO_YIELD)
    corbo_wake(parent->waker);
  return result == CORBO_READY ? CORBO_READY : CORBO_PENDING;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_wait(CorboTask h, CorboContext *parent) noexcept
    try {
  if (!parent || parent->waker.runtime != h.runtime || parent->task.id == h.id)
    corbo::fail("invalid completion waiter");
  auto t = lookup(h);
  std::lock_guard<std::mutex> guard(h.runtime->lock);
  if (t->mode == Mode::Created || t->mode == Mode::Child)
    corbo::fail("completion wait requires launched task");
  if (t->done)
    return 1;
  auto w = parent->waker;
  if (std::none_of(t->waiters.begin(), t->waiters.end(),
                   [&](CorboWaker old) { return old.id == w.id; }))
    t->waiters.push_back(w);
  return 0;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_take(CorboTask h, CorboTaskResult *result) noexcept try {
  if (!result) corbo::fail("null result binding destination");
  *result = {};
  auto t = lookup(h);
  auto r = h.runtime;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    if (!t->handle || !t->done || t->running || t->cleaning)
      corbo::fail("result consumed twice or before completion");
    t->handle = false;
    t->cleaning = true;
    ++r->disposing;
  }
  if (t->thread.joinable()) t->thread.join();
  if (!t->failed) {
    auto ctx = context(r, t);
    try {
      corbo::detail::Workspace active(ctx);
      t->definition->callbacks.take(pointer(t->frame_stack, t->frame), &ctx, result);
      if (result->is_constant > 1 || (result->is_constant && result->stack))
        corbo::fail("invalid constant result metadata");
      if (result->stack) {
        auto binding=corbo_address_binding(result->stack,result->address);
        result->stack=binding.stack;
        if (result->stack == t->workspace)
          corbo::fail("taken result cannot outlive its task workspace");
        auto info = corbo_address_info(result->stack, result->address);
        (void)info;
        if (t->options.release_frame && result->address.stack == t->frame.stack &&
            result->address.slot == t->frame.slot)
          corbo::fail("taken result cannot reside in a released frame");
      } else if (!corbo::empty_address(result->address)) {
        corbo::fail("invalid unit result binding");
      }
    } catch (...) {
      corbo::fail("result callback threw an exception");
    }
  }
  cleanup(r, t, t->failed ? CORBO_DROP_LAUNCH_FAILED : CORBO_DROP_CONSUMED);
  return !t->failed;
} catch (...) {
  corbo::fail("native runtime exception");
}
// Keep the generated frame alive until the typed consumer has saved the
// complete result binding, including any component and growth authority.
extern "C" uint32_t corbo_task_complete(CorboTask h) noexcept try {
  auto t = lookup(h);
  auto r = h.runtime;
  {
    std::unique_lock<std::mutex> guard(r->lock);
    if (t->mode == Mode::Created) {
      start(r, t, Mode::Local);
    } else {
      if (t->mode == Mode::Local || t->mode == Mode::Child)
        corbo::fail("task already belongs to a polling root");
      wait_until(r, guard, [&] { return t->done; });
      return !t->failed;
    }
  }
  dedicated(r, t);
  return 1;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_task_join(CorboTask h, CorboTaskResult *result) noexcept try {
  auto t = lookup(h);
  auto r = h.runtime;
  {
    std::unique_lock<std::mutex> guard(r->lock);
    if (t->mode == Mode::Created || t->mode == Mode::Local ||
        t->mode == Mode::Child)
      corbo::fail("join requires a launched task");
    wait_until(r, guard, [&] { return t->done; });
  }
  return corbo_task_take(h, result);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_task_block_on(CorboTask h, CorboTaskResult *result) noexcept try {
  auto t = lookup(h);
  auto r = h.runtime;
  {
    std::lock_guard<std::mutex> guard(r->lock);
    start(r, t, Mode::Local);
  }
  dedicated(r,t);
  corbo_task_take(h, result);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_task_drop(CorboTask h) noexcept try {
  auto t = lookup(h);
  auto r = h.runtime;
  bool dispose = false;
  CorboDropReason reason = CORBO_DROP_UNSTARTED;
  {
    std::unique_lock<std::mutex> guard(r->lock);
    // The built-in consuming join is required for every launched handle.
    // The scheduler can drive queued work while this worker waits. A lazy
    // frame that was never launched must still take the unstarted path.
    if (t->offloaded || t->bound)
      wait_until(r, guard, [&] { return t->done; });
    if (!t->handle || t->cleaning)
      corbo::fail("task handle dropped twice");
    if (t->mode == Mode::Local && !t->done)
      corbo::fail("drop during local execution");
    t->handle = false;
    if (t->done || t->mode == Mode::Created || t->mode == Mode::Child) {
      if (t->running)
        corbo::fail("destruction during active poll");
      if (t->mode == Mode::Child && !t->done) {
        --r->active;
        t->done = true;
        reason = CORBO_DROP_SUSPENDED;
      } else if (t->done)
        reason = t->failed ? CORBO_DROP_LAUNCH_FAILED : CORBO_DROP_ABANDONED;
      t->cleaning = true;
      ++r->disposing;
      dispose = true;
    }
    r->ready.notify_all();
  }
  if (t->thread.joinable())
    t->thread.join();
  if (dispose)
    cleanup(r, t, reason);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint32_t corbo_runtime_pending(CorboRuntime *r) noexcept {
  std::lock_guard<std::mutex> guard(r->lock);
  return !r->tasks.empty() || r->active || r->disposing;
}
extern "C" void corbo_runtime_close(CorboRuntime *r) noexcept try {
  if (!r)
    return;
  if (inside_hook == r)
    corbo::fail("shutdown inside scheduler hook");
  {
    std::unique_lock<std::mutex> guard(r->lock);
    for (auto &entry : r->tasks)
      if (entry.second->handle)
        corbo::fail("shutdown with live task handles");
    r->ready.wait(guard, [&] { return r->active == 0 && r->disposing == 0; });
    r->stopping = true;
    r->ready.notify_all();
  }
  for (auto &thread : r->workers)
    thread.join();
  for (auto &worker : r->blocking)
    worker.second.join();
  if (r->custom)
    hook(r, [&] {
      r->scheduler.stop(r->scheduler_state);
      return 1u;
    });
  for (auto &thread : r->custom_workers)
    thread.join();
  if (!r->tasks.empty())
    corbo::fail("runtime task registry not empty at shutdown");
  delete r;
} catch (...) {
  corbo::fail("native runtime exception");
}
