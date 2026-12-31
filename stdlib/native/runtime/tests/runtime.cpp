#include "corbo/boot.hpp"
#include "corbo/vector.hpp"
#include "corbo/sync.hpp"
#define CHECK(condition)                                                       \
  do {                                                                         \
    if (!(condition)) {                                                        \
      std::fprintf(stderr, "test failed: %s (%s:%d)\n", #condition, __FILE__,  \
                   __LINE__);                                                  \
      std::abort();                                                            \
    }                                                                          \
  } while (false)
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <mutex>
#include <new>
#include <thread>
#include <vector>
#ifndef _WIN32
#include <sys/resource.h>
#endif
using namespace std::chrono_literals;
static CorboRuntimeConfig config(uint32_t workers = 2) {
  return {CORBO_RUNTIME_ABI_VERSION, workers, 1u << 20};
}
static void memory() {
  auto s = corbo_stack_open(1u << 24);
  auto page = corbo_stack_info(s).page_size;
  CHECK(corbo_stack_info(s).committed_bytes == 0);
  auto mark = corbo_stack_mark(s);
  auto a = corbo_stack_reserve(s, 32, 8, 0);
  auto gap = corbo_stack_reserve(s, 4 * page, page, page);
  auto b = corbo_stack_reserve(s, page, page, 0);
  CHECK(corbo_stack_info(s).committed_bytes == 0);
  auto view = corbo_address_derive(s, a, 8, 8, 8);
  CHECK(corbo_address_info(s, view).size == 8);
  *static_cast<uint64_t *>(corbo_address_access(s, view, 0, 8, 8)) = 42;
  *static_cast<uint8_t *>(corbo_address_access(s, b, 0, 1, 1)) = 9;
  CHECK(corbo_stack_info(s).committed_bytes == 2 * page);
  CHECK(*static_cast<uint64_t *>(corbo_address_access(s, a, 8, 8, 8)) == 42);
  corbo_address_check(s, a, 32, 0, 1);
  corbo_address_access(s, a, 32, 0, 1);
  CHECK(corbo_stack_info(s).committed_bytes == 2 * page);
  auto cursor = corbo_stack_info(s).cursor;
  corbo_stack_release(s, a);
  CHECK(corbo_stack_info(s).cursor == cursor);
  CHECK(corbo_stack_reclaim(s) == 0);
  corbo_stack_release(s, b);
  corbo_stack_release(s, gap);
  corbo_stack_reset(s, mark);
  CHECK(corbo_stack_info(s).cursor == 0);
  CHECK(corbo_stack_info(s).committed_bytes == 0);
  CHECK(corbo_stack_reclaim(s) == 0);
  auto z1 = corbo_stack_reserve(s, 0, 1, 0),
       z2 = corbo_stack_reserve(s, 0, 1, 0);
  CHECK(corbo_address_info(s, z1).offset != corbo_address_info(s, z2).offset);
  corbo_stack_release(s, z2);
  corbo_stack_release(s, z1);
  // Reused whole tail pages are protected even if an old payload committed
  // them.
  corbo_stack_set_reclaim_threshold(s, 4 * page);
  auto old = corbo_stack_reserve(s, 3 * page, page, 0);
  std::memset(corbo_address_access(s, old, 0, 3 * page, 1), 77, 3 * page);
  corbo_stack_release(s, old);
  auto guarded = corbo_stack_reserve(s, page, page, page);
  CHECK(corbo_stack_info(s).committed_bytes == 2 * page);
  corbo_stack_release(s, guarded);
  CHECK(corbo_stack_reclaim(s) == 2 * page);
  corbo_stack_close(s);
  // Marks prevent automatic rewinds below an active boundary.
  s = corbo_stack_open(1024);
  auto item = corbo_stack_reserve(s, 32, 8, 0);
  mark = corbo_stack_mark(s);
  corbo_stack_release(s, item);
  CHECK(corbo_stack_info(s).cursor == 32);
  corbo_stack_reset(s, mark);
  CHECK(corbo_stack_info(s).cursor == 0);

  // The merged dead interval crosses both marks. Neither can pop through
  // its parent, even with alignment padding and forbidden tails.
  auto first = corbo_stack_reserve(s, 3, 1, 0);
  auto outer = corbo_stack_mark(s);
  auto second = corbo_stack_reserve(s, 5, 16, 3);
  auto inner = corbo_stack_mark(s);
  auto third = corbo_stack_reserve(s, 2, 8, 0);
  auto fourth = corbo_stack_reserve(s, 1, 1, 0);
  corbo_stack_release(s, third);
  corbo_stack_release(s, first);
  corbo_stack_release(s, second);
  corbo_stack_release(s, fourth);
  CHECK(corbo_stack_info(s).cursor == 24);
  corbo_stack_reset(s, inner);
  CHECK(corbo_stack_info(s).cursor == 3);
  corbo_stack_reset(s, outer);
  CHECK(corbo_stack_info(s).cursor == 0);
  corbo_stack_close(s);
}
static void component_operands() {
  auto* s=corbo_stack_open(16384);
  auto cell=corbo_stack_reserve(s,16,8,0);
  auto payload=corbo_stack_reserve(s,8,8,0);
  corbo_component_operand_set(s,cell,0,CorboOperand{nullptr,{},UINT64_MAX,1,0});
  auto constant=corbo_component_operand(s,cell,0,8,8);
  CHECK(constant.is_constant && constant.constant==UINT64_MAX && !constant.stack);
  CHECK(corbo_stack_info(s).committed_bytes==0);
  corbo_component_binding_set(s,cell,0,CorboBinding{s,payload});
  auto owned=corbo_component_operand(s,cell,0,8,8);
  CHECK(!owned.is_constant && owned.stack==s && owned.address.slot==payload.slot);
  corbo_component_clear(s,cell,0);
  auto empty=corbo_component_operand(s,cell,0,8,8);
  CHECK(!empty.is_constant && !empty.stack);
  corbo_component_operand_set(s,cell,0,CorboOperand{nullptr,{},7,1,0});
  corbo_stack_release(s,cell);
  auto replacement=corbo_stack_reserve(s,16,8,0);
  CHECK(!corbo_component_operand(s,replacement,0,8,8).is_constant);
  CHECK(corbo_stack_info(s).committed_bytes==0);
  corbo_stack_release(s,replacement);corbo_stack_release(s,payload);corbo_stack_close(s);
}
struct Counts {
  std::atomic<int> polls{0}, takes{0}, drops{0}, reason{-1};
};

static void synchronization() {
  corbo_sync::Channel queue(1);
  CHECK(queue.send(5));
  std::thread sender([&] { CHECK(!queue.send(7)); });
  queue.close();
  sender.join();
  uint64_t value = 0;
  CHECK(queue.receive(value) && value == 5);
  CHECK(!queue.receive(value));

  corbo_sync::BlockingLock blocking;
  int counter = 0;
  auto increment = [&] {
    for (int i = 0; i < 1000; ++i) {
      std::lock_guard<corbo_sync::BlockingLock> guard(blocking);
      ++counter;
    }
  };
  std::thread worker(increment);
  increment();
  worker.join();
  CHECK(counter == 2000);

  using Lock = corbo_sync::AsyncLock;
  Lock lock;
  Lock::Waiter owner, first, middle, last;
  CHECK(lock.poll(owner, {}) == CORBO_READY);
  CHECK(lock.poll(first, {}) == CORBO_PENDING);
  CHECK(lock.poll(middle, {}) == CORBO_PENDING);
  CHECK(lock.poll(last, {}) == CORBO_PENDING);
  CHECK(lock.poll(first, {}) == CORBO_PENDING);
  CHECK(lock.first == &first && lock.last == &last && first.next == &middle);
  lock.cancel(middle);
  CHECK(first.next == &last && last.prev == &first);
  lock.leave();
  CHECK(first.phase == Lock::Waiter::Granted);
  lock.cancel(first);
  CHECK(lock.poll(last, {}) == CORBO_READY);
  std::thread release([&] { lock.leave(); });
  release.join();
  CHECK(!lock.acquired && !lock.first && !lock.last);
  for (int i = 0; i < 50; ++i) {
    Lock::Waiter holder, cancelled;
    CHECK(lock.poll(holder, {}) == CORBO_READY);
    CHECK(lock.poll(cancelled, {}) == CORBO_PENDING);
    std::thread handoff([&] { lock.leave(); });
    lock.cancel(cancelled);
    handoff.join();
    CHECK(!lock.acquired && !lock.first && !lock.last);
  }
}

// Model a noncopyable native owner with two distinct Corbo reservations.
// Its finalizer must still see both roots, even on an early C++ return.
struct LocalPair {
  corbo::Reservation descriptor;
  corbo::Reservation region;
  int& finalized;

  LocalPair(const corbo::Attachment& runtime, int& count) noexcept
      : descriptor(runtime.reserve(16, 8)),
        region(runtime.reserve(1024, 8, 32)),
        finalized(count) {}
  ~LocalPair() noexcept {
    const auto d = descriptor.binding();
    const auto r = region.binding();
    corbo_address_check(d.stack, d.address, 0, 16, 8);
    corbo_address_check(r.stack, r.address, 0, 1024, 8);
    ++finalized;
  }
};

// A user-defined item with one inline u64 and observable typed cleanup.
struct Counted {};
template<> struct corbo::VectorItem<Counted> {
  static constexpr uint64_t stride = 8, alignment = 8;
  static inline uint64_t destroyed = 0;
  static auto map(CorboBinding slot) noexcept {
    return corbo::VectorItem<uint64_t>::map(slot);
  }
  static void construct(CorboBinding slot, uint64_t a, uint64_t b) noexcept {
    map(slot).store(a + b);
  }
  static void destroy(CorboBinding slot) noexcept {
    destroyed = destroyed * 10 + map(slot).load();
  }
};

template<class T>
static void scalar_vector(corbo::Runtime& runtime, T value) {
  auto owner = runtime.create<corbo::Vector<T>>(64);
  owner.push(value);
  auto attached = corbo::Vector<T>::attach(owner.binding());
  CHECK(attached.len() == 1 && attached.index(0).load() == value);
  attached.index(0).store(T{});
  CHECK(owner.index(0).load() == T{});
}

static void vectors() {
  corbo::Runtime runtime(1u << 20);
  auto* s = runtime.stack();
  const auto baseline = corbo_memory_stats().occupied;
  static_assert(!std::is_copy_constructible_v<corbo::Vector<uint64_t>>);
  static_assert(sizeof(corbo::VectorAccess<uint64_t>) == sizeof(CorboBinding));
  scalar_vector(runtime, true);
  scalar_vector(runtime, int8_t{-1});
  scalar_vector(runtime, uint8_t{255});
  scalar_vector(runtime, int16_t{-42});
  scalar_vector(runtime, uint16_t{65000});
  scalar_vector(runtime, int32_t{-123456});
  scalar_vector(runtime, uint32_t{123456});
  scalar_vector(runtime, int64_t{-123456789});
  scalar_vector(runtime, uint64_t{UINT64_MAX});
  scalar_vector(runtime, 0.125f);
  scalar_vector(runtime, -0.5);
  {
    auto owner = runtime.create<corbo::Vector<Counted>>(25);
    CHECK(owner.capacity() == 3 && owner.is_empty());
    CHECK(corbo_stack_info(s).cursor == 16 + 32 + 8);
    CHECK(corbo_memory_stats().occupied == baseline + 16);
    owner.push(0, 1);
    auto first = owner.index(0).slot;
    {
      auto attached = corbo::Vector<Counted>::attach(owner.binding());
      CHECK(attached.len() == 1 && attached.index(0).load() == 1);
      attached.push(1, 1);
      owner.push(1, 2);
      CHECK(attached.len() == 3 && attached.capacity() == 3);
      CHECK(corbo_memory_stats().occupied == baseline + 16 + 24);
      const auto last = attached.index(2).slot;
      CHECK(attached.drop_last() == 2);
      CHECK(corbo::VectorItem<Counted>::destroyed == 3);
      attached.push(2, 2);
      auto reused = owner.index(2).slot;
      CHECK(reused.address.slot == last.address.slot && reused.address.start == last.address.start);
    }
    CHECK(corbo::VectorItem<Counted>::destroyed == 3);
    CHECK(owner.len() == 3 && owner.index(2).load() == 4);
    CHECK(first.address.start == owner.index(0).slot.address.start);
  }
  CHECK(corbo::VectorItem<Counted>::destroyed == 3421);
  CHECK(corbo_stack_info(s).cursor == 0 && corbo_stack_info(s).live_slots == 0);
  {
    auto words = runtime.create<corbo::Vector<corbo::String>>(64);
    char source[] = "text";
    words.push(source, 128);
    source[0] = 'x';
    words.push("", 32);
    CHECK(words.index(0) == "text" && words.index(1).empty());
    CHECK(corbo_stack_info(s).live_slots == 4);
    words.clear();
    CHECK(words.is_empty() && corbo_stack_info(s).live_slots == 2);
    words.push(std::string_view("a\0b", 3), 3);
    CHECK(words.index(0) == std::string_view("a\0b", 3));
  }
  CHECK(corbo_stack_info(s).cursor == 0 && corbo_memory_stats().occupied == baseline);

  // The actual data field can be embedded and can designate another stack.
  corbo::Runtime other(1u << 20);
  auto holder = runtime.current().reserve(32, 8);
  auto region = other.current().reserve(16, 8, 8);
  CorboBinding field{s, corbo_address_derive(s, holder.binding().address, 8, 16, 8)};
  corbo::detail::Sequence(field).initialize(region.binding());
  auto view = corbo::Vector<uint64_t>::attach(field);
  view.push(10);
  view.index(0).store(42);
  CHECK(view.index(0).slot.stack == other.stack() && view.index(0).load() == 42);
  CHECK(view.capacity() == 2);
  {
    // A narrowed descriptor has only the current prefix, no growth grant.
    auto slice = runtime.current().reserve(16, 8);
    auto b = slice.binding();
    auto current = corbo_position_binding(s, field.address, 0).current;
    auto word = corbo_address_export(current.stack, current.address);
    uint64_t words[] = {word, 1};
    std::memcpy(corbo_address_access(s, b.address, 0, 16, 8), words, 16);
    corbo_component_binding_set(s, b.address, 0, current);
    auto part = corbo::Vector<uint64_t>::attach(b);
    CHECK(part.capacity() == 1 && part.index(0).load() == 42);
  }
  view.clear();
}

static void native_scopes() {
  corbo::Runtime first(1 << 20, 1), second(1 << 20, 1);
  auto* s = first.stack();
  auto* executor = second.execution();
  auto before = corbo_stack_info(s);
  auto context = first.current().context;
  context.region_size = 1024;
  const void* opaque = &context;
  auto runtime = corbo::Runtime::attach(opaque);
  CHECK(runtime.context.config == context.config);
  CHECK(runtime.context.workspace == s);
  CHECK(!runtime.context.execution);
  CHECK(second.current().context.execution == executor);
  CHECK(before.cursor == corbo_stack_info(s).cursor);
  CHECK(before.committed_bytes == corbo_stack_info(s).committed_bytes);

  int finalized = 0;
  {
    corbo::NativeScope outer(runtime);
    auto parent = runtime.reserve(8, 8);
    const auto after_parent = corbo_stack_info(s);
    auto nested = [&](bool skip) {
      corbo::NativeScope inner(runtime);
      if (skip) return;
      auto value = runtime.create<LocalPair>(finalized);
      CHECK(corbo_stack_info(s).live_slots == after_parent.live_slots + 2);
      CHECK(!corbo_stack_info(second.stack()).live_slots);
      return;
    };
    nested(true);
    CHECK(!finalized);
    for (int i = 1; i <= 3; ++i) {
      nested(false);
      CHECK(finalized == i);
      CHECK(corbo_stack_info(s).cursor == after_parent.cursor);
      CHECK(corbo_stack_info(s).live_slots == after_parent.live_slots);
    }
    CHECK(corbo_stack_info(s).committed_bytes == before.committed_bytes);
  }
  CHECK(corbo_stack_info(s).cursor == before.cursor);
  CHECK(corbo_stack_info(s).live_slots == before.live_slots);
  {
    auto root = second.create<LocalPair>(finalized);
    CHECK(corbo_stack_info(second.stack()).live_slots == 2);
  }
  CHECK(finalized == 4);
}

static void physical_reclamation() {
  const auto baseline = corbo_memory_stats();
  corbo::Runtime runtime(1 << 24);
  auto* s = runtime.stack();
  auto page = corbo_stack_info(s).page_size;
  auto touch = [&](CorboAddress a, uint64_t offset = 0) {
    return static_cast<uint8_t*>(corbo_address_access(s, a, offset, 1, 1));
  };
  auto live = corbo_stack_reserve(s, 1, 1, 0);
  *touch(live) = 37;
  auto upper = corbo_stack_reserve(s, 2 * page, 1, 0);
  *touch(upper, page) = 9;
  *touch(upper, 2 * page - 1) = 11;
  CHECK(corbo_stack_info(s).committed_bytes == 3 * page);
  corbo_stack_release(s, upper);
  CHECK(corbo_stack_info(s).cursor == 1);
  CHECK(corbo_stack_info(s).committed_bytes == page);
  CHECK(*touch(live) == 37);
  auto again = corbo_stack_reserve(s, 2 * page, 1, 0);
  CHECK(again.start == upper.start && *touch(again, page) == 0);
  corbo_stack_release(s, again);

  // The protected floor cannot be crossed until its mark closes.
  auto mark = corbo_stack_mark(s);
  corbo_stack_release(s, live);
  CHECK(corbo_stack_info(s).committed_bytes == page);
  corbo_stack_leave(s, mark);
  CHECK(!corbo_stack_info(s).cursor && !corbo_stack_info(s).committed_bytes);

  // Two touched pages separated by a large virtual gap. Reusing the
  // same suffix cannot count one page twice towards the threshold.
  runtime.set_reclaim_threshold(page + 1);
  auto low = corbo_stack_reserve(s, page, page, 0);
  *touch(low) = 31;
  for (int i = 0; i < 3; ++i) {
    auto high = corbo_stack_reserve(s, 32 * page, page, page);
    *touch(high, 31 * page) = 11;
    corbo_stack_release(s, high);
    CHECK(corbo_stack_info(s).cursor == page);
    CHECK(corbo_stack_info(s).committed_bytes == 2 * page);
    CHECK(*touch(low) == 31);
  }
  corbo_stack_release(s, low);
  CHECK(!corbo_stack_info(s).committed_bytes);
  CHECK(corbo_memory_stats().committed == baseline.committed);

  // A deferred hole underneath a survivor is never a reclaimable suffix.
  auto older = corbo_stack_reserve(s, page, page, 0);
  auto survivor = corbo_stack_reserve(s, page, page, 0);
  *touch(older) = 4;
  *touch(survivor) = 5;
  corbo_stack_release(s, older);
  CHECK(corbo_stack_reclaim(s) == 0);
  CHECK(*touch(survivor) == 5);
  corbo_stack_release(s, survivor);
  CHECK(!corbo_stack_info(s).committed_bytes);
  CHECK(!corbo_stack_info(s).cursor);

  auto last = corbo_stack_reserve(s, page, page, 0);
  *touch(last) = 12;
  auto inner = corbo_stack_mark(s);
  corbo_stack_release(s, last);
  corbo_stack_reset(s, inner);
  CHECK(!corbo_stack_info(s).cursor);
  CHECK(corbo_stack_info(s).committed_bytes == page);
  runtime.current().set_reclaim_threshold(0);
  CHECK(!corbo_stack_info(s).committed_bytes);
  CHECK(corbo_stack_info(s).capacity == (1 << 24));
}

static void local_cleanup() {
  corbo::Runtime runtime(1 << 20);
  auto* stack = runtime.stack();
  auto page = corbo_stack_info(stack).page_size;
  runtime.set_reclaim_threshold(3 * page);
  int order = 0;
  auto initialize = [](CorboBinding b) noexcept {
    auto* p = corbo_address_access(b.stack, b.address, 0, 1, 1);
    *static_cast<uint8_t*>(p) = 42;
  };
  auto finish = [&](CorboBinding b) noexcept {
    CHECK(*static_cast<const uint8_t*>(corbo_address_read(b.stack, b.address, 0, 1, 1)) == 42);
    CHECK(corbo_stack_info(b.stack).live_slots == 2);
    order = order * 10 + 1;
  };
  {
    auto first = runtime.create(page, page, 0, initialize,
        [&](CorboBinding b) noexcept {
          CHECK(corbo_stack_info(b.stack).live_slots == 1);
          CHECK(*static_cast<const uint8_t*>(corbo_address_read(b.stack, b.address, 0, 1, 1)) == 42);
          order = order * 10 + 2;
        });
    static_assert(!std::is_copy_constructible_v<decltype(first)>);
    static_assert(!std::is_move_constructible_v<decltype(first)>);
    auto nested = [&]() {
      corbo::NativeScope mark(runtime.current());
      auto second = runtime.current().create(page, page, page, initialize, finish);
      CHECK(second.binding().address.start > first.binding().address.start);
      return 7;
    };
    CHECK(nested() == 7 && order == 1);
    CHECK(corbo_stack_info(stack).cursor == page);
  }
  CHECK(order == 12);
  CHECK(!corbo_stack_info(stack).live_slots && !corbo_stack_info(stack).cursor);
  CHECK(corbo_stack_info(stack).committed_bytes == 2 * page);
  CHECK(corbo_stack_reclaim(stack) == 2 * page);
  CHECK(order == 12);
}

static void surviving_item_region() {
  const auto baseline = corbo_memory_stats().occupied;
  corbo::Runtime owner(1 << 20);
  auto runtime = owner.current();
  auto* s = owner.stack();
  auto descriptor = runtime.reserve(16,8);
  auto holder = descriptor.binding().address;
  auto data = runtime.reserve(1024,8,16);
  auto backing = data.binding().address;
  auto empty = corbo_address_derive(s,backing,0,0,8);
  corbo_position_binding_set(s,holder,0,{{s,empty},{s,backing}});
  const auto initial = corbo_stack_info(s);
  auto slot = corbo_position_prepare(s,holder,0,16,8);
  CorboAddress child{};
  {
    corbo::NativeScope outer(runtime);
    auto older = runtime.reserve(48,8);
    {
      corbo::NativeScope inner(runtime);
      auto source = runtime.reserve(8,8);
      child = corbo_reserve_item_region(s,slot.address,1024,initial.page_size,16);
      auto prefix = corbo_address_derive(s,child,0,3,1);
      std::memcpy(corbo_address_access(s,prefix,0,3,1), "abc", 3);
      corbo_position_binding_set(s,slot.address,0,{{s,prefix},{s,child}});
      corbo_position_commit(s,holder,0,slot);
      auto younger = runtime.reserve(40,initial.page_size);
      const auto extra = younger.binding();
      corbo_address_access(s,extra.address,0,40,1);
      CHECK(corbo_stack_info(s).committed_bytes == initial.committed_bytes + 2 * initial.page_size);
    }
    CHECK(corbo_stack_info(s).cursor == child.top);
  }
  CHECK(corbo_stack_info(s).cursor == child.top);
  CHECK(corbo_stack_info(s).live_slots == initial.live_slots + 1);
  CHECK(corbo_stack_info(s).committed_bytes == initial.committed_bytes + initial.page_size);
  CHECK(corbo_memory_stats().occupied == baseline + 16 + 16 + 3);
  auto stored = corbo_position_binding(s,slot.address,0).current;
  CHECK(stored.address.slot == child.slot);
  CHECK(!std::memcmp(corbo_address_read(s,stored.address,0,3,1),"abc",3));
  corbo_position_shrink(s,holder,0,16);
  CHECK(corbo_stack_info(s).cursor == initial.cursor);
  CHECK(corbo_stack_info(s).live_slots == initial.live_slots);
  CHECK(corbo_stack_info(s).committed_bytes == initial.committed_bytes);
  CHECK(corbo_memory_stats().occupied == baseline + 16);
}

static void nested_regions() {
  const auto initial = corbo_memory_stats();
  auto* s = corbo_stack_open(1u << 20);
  auto holder = corbo_stack_reserve(s,16,8,0);
  auto backing = corbo_stack_reserve(s,65536,8,16);
  auto empty = corbo_address_derive(s,backing,0,0,8);
  corbo_position_binding_set(s,holder,0,{{s,empty},{s,backing}});
  auto first = corbo_position_prepare(s,holder,0,16,8);
  auto a = corbo_reserve_item_region(s,first.address,65536,8,16);
  auto prefix = corbo_address_derive(s,a,0,3,1);
  corbo_position_binding_set(s,first.address,0,{{s,prefix},{s,a}});
  corbo_position_commit(s,holder,0,first);
  CHECK(corbo_memory_stats().occupied == initial.occupied+16+16+3);
  auto second = corbo_position_prepare(s,holder,0,16,8);
  auto b = corbo_reserve_item_region(s,second.address,4096,8,16);
  CHECK(a.slot!=b.slot && a.end<b.start);
  auto second_empty = corbo_address_derive(s,b,0,0,8);
  corbo_position_binding_set(s,second.address,0,{{s,second_empty},{s,b}});
  corbo_position_commit(s,holder,0,second);
  corbo_position_shrink(s,holder,0,16);
  CHECK(corbo_memory_stats().occupied == initial.occupied+16+16+3);
  CHECK(corbo_position_binding(s,first.address,0).current.address.slot == a.slot);
  auto reused = corbo_position_prepare(s,holder,0,16,8);
  CHECK(!corbo_component_operand(s,reused.address,0,0,1).stack);
  auto c = corbo_reserve_item_region(s,reused.address,4096,8,16);
  CHECK(c.slot!=b.slot && c.start==b.start);
  corbo_position_commit(s,holder,0,reused);
  corbo_stack_release(s,backing);
  corbo_stack_release(s,holder);
  corbo_stack_close(s);
  CHECK(corbo_memory_stats().occupied == initial.occupied);
}

static void positions() {
  const auto baseline = corbo_memory_stats();
  auto* data=corbo_stack_open(1u<<20);
  auto* host=corbo_stack_open(1u<<20);
  auto page=corbo_stack_info(data).page_size;
  auto capacity=corbo_stack_reserve(data,4*page,page,page);
  auto holder=corbo_stack_reserve(host,16,8,0);
  auto empty=corbo_address_derive(data,capacity,0,0,8);
  auto before=corbo_stack_info(data);
  auto* pointer=corbo_address_pointer(data,capacity,0,0,1);
  corbo_position_binding_set(host,holder,0,{{data,empty},{data,capacity}});
  CHECK(corbo_memory_stats().occupied == baseline.occupied+16);
  auto p=corbo_position_binding(host,holder,0);
  CHECK(p.current.stack==data && p.growth_limit.stack==data);
  CHECK(corbo_address_info(data,p.current.address).size==0);
  CHECK(corbo_address_info(data,p.growth_limit.address).size==4*page);
  auto cell=corbo_position_prepare(host,holder,0,8,8);
  CHECK(corbo_stack_info(data).cursor==before.cursor);
  CHECK(corbo_stack_info(data).committed_bytes==0);
  CHECK(corbo_stack_info(host).committed_bytes==0);
  CHECK(corbo_address_info(data,corbo_position_binding(host,holder,0).current.address).size==0);
  *static_cast<uint64_t*>(corbo_address_access(cell.stack,cell.address,0,8,8))=42;
  p=corbo_position_commit(host,holder,0,cell);
  CHECK(corbo_stack_info(data).committed_bytes==page);
  CHECK(corbo_memory_stats().occupied == baseline.occupied+24);
  CHECK(corbo_address_info(data,p.current.address).size==8);
  CHECK(corbo_address_info(data,empty).size==0); // Views themselves never widen.
  CHECK(corbo_address_pointer(data,p.current.address,0,0,1)==pointer);
  CHECK(*static_cast<const uint64_t*>(corbo_address_read(data,p.current.address,0,8,8))==42);
  auto derived=corbo_stack_reserve(host,16,8,0);
  auto narrowed=corbo_address_derive(data,p.current.address,2,3,1);
  corbo_position_binding_set(host,derived,0,{{data,narrowed},{}});
  CHECK(!corbo_position_binding(host,derived,0).growth_limit.stack);
  auto ordinary=corbo_component_binding(host,holder,0,8,8);
  CHECK(ordinary.stack==data && ordinary.address.slot==p.current.address.slot &&
        ordinary.address.start==p.current.address.start && ordinary.address.end==p.current.address.end);
  auto next=corbo_position_prepare(host,holder,0,16,8);
  std::memset(corbo_address_access(data,next.address,0,16,8),7,16);
  p=corbo_position_commit(host,holder,0,next);
  CHECK(corbo_address_info(data,p.current.address).size==24);
  CHECK(corbo_address_info(data,p.growth_limit.address).size==4*page);
  CHECK(corbo_address_info(data,corbo_position_binding(host,derived,0).current.address).size==3);
  // Ordinary replacement and clear cannot retain stale growth authority.
  corbo_component_binding_set(host,holder,0,p.current);
  CHECK(!corbo_position_binding(host,holder,0).growth_limit.stack);
  corbo_position_binding_set(host,holder,0,p);
  corbo_component_operand_set(host,holder,0,{nullptr,{},17,1,0});
  CHECK(!corbo_position_binding(host,holder,0).current.stack);
  corbo_position_binding_set(host,holder,0,p);
  corbo_component_clear(host,holder,0);
  CHECK(!corbo_position_binding(host,holder,0).growth_limit.stack);
  corbo_position_binding_set(host,holder,0,p);
  corbo_stack_release(host,derived);corbo_stack_release(host,holder);
  auto replacement=corbo_stack_reserve(host,16,8,0);
  CHECK(corbo_address_info(host,replacement).offset==0);
  CHECK(!corbo_position_binding(host,replacement,0).current.stack);
  corbo_stack_release(data,capacity);corbo_stack_reclaim(data);
  CHECK(corbo_stack_info(data).committed_bytes==0);
  // Bounds bookkeeping alone does not materialize an initialized prefix. This
  // kernel test supplies extent evidence, not source construction semantics.
  auto sparse=corbo_stack_reserve(data,4*page,page,page);
  auto prefix=corbo_address_derive(data,sparse,0,3*page,8);
  corbo_position_binding_set(host,replacement,0,{{data,prefix},{data,sparse}});
  cell=corbo_position_prepare(host,replacement,0,8,8);
  CHECK(corbo_stack_info(data).committed_bytes==0);
  corbo_address_access(data,cell.address,0,8,8);
  p=corbo_position_commit(host,replacement,0,cell);
  CHECK(corbo_stack_info(data).committed_bytes==page);
  CHECK(corbo_address_info(data,p.current.address).size==3*page+8);
  CHECK(corbo_stack_info(data).cursor==before.cursor);
  corbo_stack_release(host,replacement);corbo_stack_release(data,sparse);
  corbo_stack_reclaim(data);corbo_stack_close(data);corbo_stack_close(host);
  const auto end = corbo_memory_stats();
  CHECK(end.reserved == baseline.reserved && end.committed == baseline.committed);
  CHECK(end.occupied == baseline.occupied);
}
struct Frame {
  Counts *counts;
  uint64_t value;
  int pc;
  CorboStack *workspace;
  CorboTask child;
  CorboAddress result;
  CorboPollFn body;
  bool taken;
};
static Frame *frame(void *raw, CorboContext *ctx) {
  CHECK(raw == corbo_address_access(ctx->frame_stack, ctx->frame, 0,
                                    sizeof(Frame), alignof(Frame)));
  return static_cast<Frame *>(raw);
}
static CorboPoll yielding(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  if (f->workspace)
    CHECK(f->workspace == ctx->stack);
  else
    f->workspace = ctx->stack;
  if (f->pc++ < 3)
    return CORBO_YIELD;
  f->value = 91;
  return CORBO_READY;
}
static CorboPoll waking(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  if (f->pc++ == 0) {
    corbo_wake(ctx->waker);
    corbo_wake(ctx->waker);
    return CORBO_PENDING;
  }
  f->value = 73;
  return CORBO_READY;
}
static CorboPoll poll_fixture(void *raw, CorboContext *ctx) {
  auto f = frame(raw,ctx);
  auto status = f->body(raw,ctx);
  if(status==CORBO_READY)
    *static_cast<uint64_t*>(corbo_address_access(ctx->frame_stack,f->result,0,8,8))=f->value;
  return status;
}
static void take(void *raw, CorboContext *ctx, CorboTaskResult *out) {
  auto f=frame(raw,ctx); ++f->counts->takes;f->taken=true;
  *out={ctx->frame_stack,f->result,0,0,1};
}
// These fixtures deliberately copy a scalar after taking its original binding.
// This helper is not the runtime take ABI or a language aggregate transfer.
static uint32_t take_to(CorboTask t,CorboStack*s,CorboAddress destination) {
  CorboTaskResult result{};auto ok=corbo_task_take(t,&result);
  if(ok){*static_cast<uint64_t*>(corbo_address_access(s,destination,0,8,8))=
    *static_cast<const uint64_t*>(corbo_address_read(result.stack,result.address,0,8,8));
    corbo_stack_release(result.stack,result.address);}
  return ok;
}
static uint32_t join_to(CorboTask t,CorboStack*s,CorboAddress destination) {
  CorboTaskResult result{};auto ok=corbo_task_join(t,&result);
  if(ok){*static_cast<uint64_t*>(corbo_address_access(s,destination,0,8,8))=
    *static_cast<const uint64_t*>(corbo_address_read(result.stack,result.address,0,8,8));
    corbo_stack_release(result.stack,result.address);}
  return ok;
}
static void block_on_to(CorboTask t,CorboStack*s,CorboAddress destination) {
  CorboTaskResult result{};corbo_task_block_on(t,&result);
  *static_cast<uint64_t*>(corbo_address_access(s,destination,0,8,8))=
    *static_cast<const uint64_t*>(corbo_address_read(result.stack,result.address,0,8,8));
  corbo_stack_release(result.stack,result.address);
}
static void drop(void *raw, CorboContext *ctx, CorboDropReason reason) {
  auto f = frame(raw, ctx);
  ++f->counts->drops;
  f->counts->reason = reason;
  if (f->child.runtime) {
    corbo_task_drop(f->child);
    f->child = {};
  }
  if(!f->taken)corbo_stack_release(ctx->frame_stack,f->result);
  f->~Frame();
}
static CorboTask task(CorboRuntime *r, CorboStack *s, Counts *c, CorboPollFn fn,
                      bool send = true, CorboTask child = {}) {
  auto result = corbo_stack_reserve(s,8,8,0);
  auto addr = corbo_stack_reserve(s, sizeof(Frame), alignof(Frame), 0);
  auto f = static_cast<Frame *>(
      corbo_address_access(s, addr, 0, sizeof(Frame), alignof(Frame)));
  ::new (f) Frame{c, 0, 0, nullptr, child, result, fn, false};
  return corbo_task_create(r, s, addr, {poll_fixture, take, drop}, {uint32_t(send), 1});
}
using ReadyQueue = std::deque<CorboFutureDescriptor>;
static uint32_t enqueue(void *queue, CorboFutureDescriptor d) {
  static_cast<ReadyQueue *>(queue)->push_back(d);
  return 1;
}

// Queue two different definitions, interleave a second provider and Babi,
// and resume on the original queue after both Pending and Yield.
static void providers() {
  static_assert(sizeof(CorboFutureDescriptor) == sizeof(void *));
  auto r = corbo_runtime_open(config(1));
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  static const CorboFutureDefinition a{"main::first@1", {poll_fixture, take, drop}};
  static const CorboFutureDefinition b{"main::second@2", {poll_fixture, take, drop}};
  ReadyQueue first, second;
  Counts ca, cb, cc, local;
  auto create = [&](const CorboFutureDefinition *def, Counts &counts, CorboPollFn body) {
    auto result = corbo_stack_reserve(s, 8, 8, 0);
    auto slot = corbo_stack_reserve(s, sizeof(Frame), alignof(Frame), 0);
    auto raw = corbo_address_access(s, slot, 0, sizeof(Frame), alignof(Frame));
    ::new (raw) Frame{&counts, 0, 0, nullptr, {}, result, body, false};
    return corbo_future_create(r, s, slot, def, {1, 1});
  };
  auto one = create(&a, ca, waking);
  auto two = create(&b, cb, yielding);
  auto three = create(&a, cc, waking);
  corbo_future_submit(one, &first, enqueue);
  corbo_future_submit(two, &first, enqueue);
  corbo_future_submit(three, &second, enqueue);
  CHECK(first.size() == 2 && second.size() == 1);
  CHECK(first.front().execution != second.front().execution);
  CHECK(!std::strcmp(corbo_future_name(first.front()), a.name));
  CHECK(!std::strcmp(corbo_future_name(first.back()), b.name));
  corbo_babi_start(r);
  corbo_babi_start(r);
  auto other = task(r, s, &local, yielding);
  CHECK(corbo_task_spawn_bound(other, 0));
  auto drive = [](ReadyQueue &q) {
    auto item = q.front();
    q.pop_front();
    return corbo_future_poll(item);
  };
  CHECK(drive(first) == CORBO_PENDING);
  CHECK(drive(first) == CORBO_YIELD);
  CHECK(first.size() == 2 && second.size() == 1);
  CHECK(join_to(other, s, out));
  corbo_babi_shutdown(r);
  while (!second.empty()) drive(second);
  CHECK(!ca.takes && cc.polls == 2);
  CHECK(take_to(three, s, out));
  while (!first.empty()) drive(first);
  CHECK(take_to(one, s, out) && take_to(two, s, out));
  corbo_wake(one);
  CHECK(first.empty() && ca.drops == 1 && cb.drops == 1 && cc.drops == 1);
  CHECK(!corbo_runtime_pending(r));
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}

// Release the launcher's segment before the first poll. A queue entry still
// owns the execution and all linked backing storage until the typed drop.
static void independent_segments() {
  auto before = corbo_memory_stats();
  auto r = corbo_runtime_open(config(1));
  auto caller = corbo_stack_open(1u << 20);
  CorboAddress frame{}, result{};
  auto host = corbo_static_reserve(caller, 16, 8, 0, &frame);
  auto payload = corbo_static_reserve(caller, 8, 8, 0, &result);
  CHECK(!corbo_stack_info(host).committed_bytes && !corbo_stack_info(payload).committed_bytes);
  corbo_cell_set(host, frame, {0, 8, 8, 8}, {payload, result, 0, 0, 1});
  static const CorboFutureDefinition def{"required-join", {
    [](void *, CorboContext *ctx) {
      auto data = corbo_cell_get(ctx->frame_stack,ctx->frame,{0,8,8,8});
      *static_cast<uint64_t *>(corbo_address_access(data.stack,data.address,0,8,8)) = 42;
      return CORBO_READY;
    },
    [](void *, CorboContext *, CorboTaskResult *) { CHECK(false); },
    [](void *, CorboContext *ctx, CorboDropReason reason) {
      CHECK(reason == CORBO_DROP_ABANDONED);
      auto data = corbo_cell_get(ctx->frame_stack,ctx->frame,{0,8,8,8});
      CHECK(*static_cast<const uint64_t *>(corbo_address_read(data.stack,data.address,0,8,8)) == 42);
    }
  }};
  auto h = corbo_future_create(r, host, frame, &def, {1, 0});
  corbo_future_attach(h, payload);
  ReadyQueue q;
  corbo_future_submit(h, &q, enqueue);
  // This provider owns its queue. Poll independently while the caller
  // waits in drop, and release the segments only after completion.
  CHECK(corbo_runtime_pending(r));
  auto d = q.front();
  q.pop_front();
  std::thread provider([d] { CHECK(corbo_future_poll(d) == CORBO_READY); });
  corbo_task_drop(h);
  CHECK(!corbo_runtime_pending(r));
  provider.join();
  corbo_stack_release(host, frame);
  corbo_stack_release(payload, result);
  corbo_stack_close(caller);

  corbo_runtime_close(r);
  auto after = corbo_memory_stats();
  CHECK(after.occupied == before.occupied && after.committed == before.committed &&
        after.reserved == before.reserved);
}

static void execution() {
  auto r = corbo_runtime_open(config());
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  Counts lazy;
  auto a = task(r, s, &lazy, yielding, false);
  CHECK(lazy.polls == 0);
  corbo_task_drop(a);
  CHECK(lazy.polls == 0 && lazy.drops == 1 &&
        lazy.reason == CORBO_DROP_UNSTARTED);
  Counts local;
  auto b = task(r, s, &local, yielding, false);
  block_on_to(b, s, out);
  CHECK(local.polls == 4 && local.takes == 1 && local.drops == 1 &&
        local.reason == CORBO_DROP_CONSUMED);
  CHECK(*static_cast<uint64_t *>(corbo_address_access(s, out, 0, 8, 8)) == 91);
  Counts wake;
  auto c = task(r, s, &wake, waking);
  auto stale = c;
  CHECK(corbo_task_spawn(c));
  CHECK(join_to(c, s, out));
  CHECK(wake.polls == 2 && wake.drops == 1);
  corbo_wake(stale);
  Counts abandoned;
  auto d = task(r, s, &abandoned, yielding);
  CHECK(corbo_task_spawn(d));
  corbo_task_drop(d);
  corbo_runtime_close(r);
  CHECK(abandoned.polls == 4 && abandoned.drops == 1 && abandoned.takes == 0);
  corbo_stack_release(s, out);
  CHECK(corbo_stack_info(s).live_slots == 0);
  corbo_stack_close(s);
}
static void stable_result_binding() {
  auto r=corbo_runtime_open(config());auto s=corbo_stack_open(1u<<20);
  Counts counts;auto t=task(r,s,&counts,yielding,false);
  // Creation reserves the result before the first poll; it initializes no result.
  CHECK(counts.polls==0);
  auto expected_frame=corbo_stack_info(s).live_slots;
  CHECK(expected_frame==2);
  CorboTaskResult result{};corbo_task_block_on(t,&result);
  CHECK(result.stack==s && counts.takes==1 && counts.drops==1);
  CHECK(corbo_stack_info(s).live_slots==1); // frame gone, result still live
  auto first=corbo_address_info(s,result.address);
  CHECK(first.size==8);
  CHECK(*static_cast<const uint64_t*>(corbo_address_read(s,result.address,0,8,8))==91);
  auto scratch=corbo_stack_reserve(s,512,8,0);corbo_stack_release(s,scratch);
  auto after=corbo_address_info(s,result.address);
  CHECK(first.offset==after.offset && first.size==after.size);
  corbo_runtime_close(r); // result is independent of task/control/workspace
  CHECK(*static_cast<const uint64_t*>(corbo_address_read(s,result.address,0,8,8))==91);
  corbo_stack_release(s,result.address);CHECK(corbo_stack_info(s).live_slots==0);
  corbo_stack_close(s);
}
static std::atomic<bool> blocking_entered{false}, unblock{false};
static CorboPoll blocking(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  blocking_entered = true;
  while (!unblock.load())
    std::this_thread::yield();
  f->value = 22;
  return CORBO_READY;
}
static void blocking_isolation() {
  auto r = corbo_runtime_open(config(1));
  auto s = corbo_stack_open(1u << 20), outstack = corbo_stack_open(64);
  auto out = corbo_stack_reserve(outstack, 8, 8, 0);
  Counts slow, fast;
  auto a = task(r, s, &slow, blocking);
  CHECK(corbo_task_spawn_blocking(a));
  while (!blocking_entered)
    std::this_thread::yield();
  auto b = task(r, s, &fast, waking);
  CHECK(corbo_task_spawn(b));
  CHECK(join_to(b, outstack, out));
  CHECK(!unblock && fast.polls == 2);
  unblock = true;
  CHECK(join_to(a, outstack, out));
  corbo_runtime_close(r);
  corbo_stack_close(s);
  corbo_stack_release(outstack, out);
  corbo_stack_close(outstack);
}
static CorboPoll child_parent(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  if (corbo_task_poll_child(f->child, ctx) != CORBO_READY)
    return CORBO_PENDING;
  auto destination = corbo_address_derive(ctx->frame_stack, ctx->frame,
                                          offsetof(Frame, value), 8, 8);
  CHECK(take_to(f->child, ctx->frame_stack, destination));
  f->child = {};
  return CORBO_READY;
}
static CorboPoll drop_on_worker(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  CHECK(corbo_task_spawn_bound(f->child, 0));
  corbo_task_drop(f->child);
  f->child = {};
  return CORBO_READY;
}
static void bound_execution() {
  auto r = corbo_runtime_open(config(1));
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  for (auto blocking : {0u, 1u}) {
    Counts c, p;
    auto child = task(r, s, &c, waking);
    CHECK(corbo_task_spawn_bound(child, blocking));
    auto parent = task(r, s, &p, child_parent, false, child);
    CHECK(corbo_task_complete(parent));
    CHECK(take_to(parent, s, out));
    CHECK(c.polls == 2 && c.drops == 1 && c.takes == 1);
    CHECK(*static_cast<uint64_t *>(corbo_address_access(s, out, 0, 8, 8)) == 73);
  }
  Counts abandoned, parent;
  auto child = task(r, s, &abandoned, yielding);
  auto outer = task(r, s, &parent, drop_on_worker, true, child);
  CHECK(corbo_task_spawn_bound(outer, 0));
  CHECK(join_to(outer, s, out));
  CHECK(abandoned.polls == 4 && abandoned.drops == 1 && !abandoned.takes);
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}

static void nested() {
  auto r = corbo_runtime_open(config());
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  Counts c, p;
  auto child = task(r, s, &c, waking, false);
  auto parent = task(r, s, &p, child_parent, false, child);
  block_on_to(parent, s, out);
  CHECK(c.polls == 2 && p.polls == 2 && c.drops == 1 && p.drops == 1);
  CHECK(*static_cast<uint64_t *>(corbo_address_access(s, out, 0, 8, 8)) == 73);
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
static CorboPoll waiting_parent(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  if (!corbo_task_wait(f->child, ctx))
    return CORBO_PENDING;
  auto destination = corbo_address_derive(ctx->frame_stack, ctx->frame,
                                          offsetof(Frame, value), 8, 8);
  CHECK(take_to(f->child, ctx->frame_stack, destination));
  f->child = {};
  return CORBO_READY;
}
static std::atomic<bool> child_parked{false}, completion_go{false},
    parent_registered{false};
static CorboWaker child_waker{};
static CorboPoll gated_child(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  if (!completion_go.load()) {
    child_waker = ctx->waker;
    child_parked.store(true);
    return CORBO_PENDING;
  }
  f->value = 88;
  return CORBO_READY;
}
static CorboPoll registered_parent(void *raw, CorboContext *ctx) {
  auto result = waiting_parent(raw, ctx);
  if (result == CORBO_PENDING)
    parent_registered = true;
  return result;
}
static void completion_wait() {
  auto r = corbo_runtime_open(config(1));
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  Counts c, p;
  auto child = task(r, s, &c, gated_child);
  CHECK(corbo_task_spawn(child));
  while (!child_parked.load())
    std::this_thread::yield();
  auto parent = task(r, s, &p, registered_parent, true, child);
  CHECK(corbo_task_spawn(parent));
  while (!parent_registered.load())
    std::this_thread::yield();
  completion_go = true;
  corbo_wake(child_waker);
  CHECK(join_to(parent, s, out));
  CHECK(c.drops == 1 && p.drops == 1);
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
static CorboPoll pending_child(void *raw, CorboContext *ctx) {
  ++frame(raw, ctx)->counts->polls;
  return CORBO_PENDING;
}
static CorboPoll discard_child(void *raw, CorboContext *ctx) {
  auto f = frame(raw, ctx);
  ++f->counts->polls;
  CHECK(corbo_task_poll_child(f->child, ctx) == CORBO_PENDING);
  return CORBO_READY;
}
static CorboPoll abandon_offload(void *raw, CorboContext *ctx) {
  corbo_offload_next(ctx);
  return discard_child(raw, ctx);
}
static void offload_lifetime() {
  auto r = corbo_runtime_open(config(1));
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  for (int i = 0; i < 32; ++i) {
    Counts c, p;
    blocking_entered = false;
    unblock = false;
    auto child = task(r, s, &c, blocking);
    auto parent = task(r, s, &p, abandon_offload, false, child);
    std::thread release([&] {
      while (!blocking_entered.load() || !p.drops.load())
        std::this_thread::yield();
      CHECK(c.drops == 0);
      unblock = true;
    });
    block_on_to(parent, s, out);
    release.join();
    CHECK(c.drops == 1 && c.reason == CORBO_DROP_ABANDONED);
    CHECK(corbo_stack_info(s).live_slots == 1);
  }
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
static void suspended_destruction() {
  auto r = corbo_runtime_open(config());
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  Counts c, p;
  auto child = task(r, s, &c, pending_child, false);
  auto parent = task(r, s, &p, discard_child, false, child);
  block_on_to(parent, s, out);
  CHECK(c.drops == 1 && c.reason == CORBO_DROP_SUSPENDED);
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
struct Custom {
  std::deque<CorboTask> ready;
  int stopped = 0;
  bool reject = false;
};
static uint32_t submit(void *raw, CorboTask t) {
  auto s = static_cast<Custom *>(raw);
  if (s->reject)
    return 0;
  s->ready.push_back(t);
  return 1;
}
static void wake_custom(void *raw, CorboTask t) {
  static_cast<Custom *>(raw)->ready.push_back(t);
}
static void stop_custom(void *raw) { ++static_cast<Custom *>(raw)->stopped; }
static CorboScheduler custom() {
  return {submit, submit, wake_custom, stop_custom};
}
static void replacement() {
  for (bool reject : {false, true}) {
    auto r = corbo_runtime_open(config());
    auto s = corbo_stack_open(1u << 20);
    auto out = corbo_stack_reserve(s, 8, 8, 0);
    Custom scheduler;
    scheduler.reject = reject;
    Counts before, after, abandoned;
    auto first = task(r, s, &before, yielding);
    CHECK(corbo_thread_spawn(first) && join_to(first, s, out));
    // A standalone thread does not close the async configuration window.
    corbo_runtime_set_scheduler(r, custom(), &scheduler);
    auto second = task(r, s, &after, yielding);
    CHECK(corbo_thread_spawn(second) && join_to(second, s, out));
    auto third = task(r, s, &abandoned, yielding);
    CHECK(corbo_thread_spawn(third));
    corbo_task_drop(third);
    CHECK(after.takes == 1 && after.drops == 1 && scheduler.ready.empty());
    CHECK(abandoned.polls == 4 && abandoned.drops == 1 && !abandoned.takes);
    Counts c;
    auto a = task(r, s, &c, waking);
    CHECK(bool(corbo_task_spawn(a)) == !reject);
    while (!scheduler.ready.empty()) {
      auto t = scheduler.ready.front();
      scheduler.ready.pop_front();
      corbo_task_poll(t);
    }
    CHECK(bool(join_to(a, s, out)) == !reject);
    CHECK(c.drops == 1 && c.reason == (reject ? CORBO_DROP_LAUNCH_FAILED
                                              : CORBO_DROP_CONSUMED));
    corbo_runtime_close(r);
    CHECK(scheduler.stopped == 1);
    corbo_stack_release(s, out);
    corbo_stack_close(s);
  }
}
struct ThreadedCustom {
  CorboRuntime *runtime;
  std::mutex lock;
  std::condition_variable ready;
  std::deque<CorboTask> tasks;
  bool started = false, stopping = false;
  std::atomic<bool> exited{false};
};
static void custom_worker(void *raw) {
  auto s = static_cast<ThreadedCustom *>(raw);
  for (;;) {
    CorboTask t;
    {
      std::unique_lock<std::mutex> guard(s->lock);
      s->ready.wait(guard, [&] { return s->stopping || !s->tasks.empty(); });
      if (s->stopping && s->tasks.empty()) {
        s->exited = true;
        return;
      }
      t = s->tasks.front();
      s->tasks.pop_front();
    }
    corbo_task_poll(t);
  }
}
static uint32_t threaded_submit(void *raw, CorboTask t) {
  auto s = static_cast<ThreadedCustom *>(raw);
  if (!s->started) {
    if (!corbo_runtime_start_worker(s->runtime, custom_worker, s))
      return 0;
    s->started = true;
  }
  {
    std::lock_guard<std::mutex> guard(s->lock);
    s->tasks.push_back(t);
    s->ready.notify_one();
  }
  return 1;
}
static void threaded_wake(void *raw, CorboTask t) {
  CHECK(threaded_submit(raw, t));
}
static void threaded_stop(void *raw) {
  auto s = static_cast<ThreadedCustom *>(raw);
  std::lock_guard<std::mutex> guard(s->lock);
  s->stopping = true;
  s->ready.notify_all();
}
static void registered_scheduler_worker() {
  auto r = corbo_runtime_open(config());
  auto s = corbo_stack_open(1u << 20);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  ThreadedCustom scheduler;
  scheduler.runtime = r;
  corbo_runtime_set_scheduler(
      r, {threaded_submit, threaded_submit, threaded_wake, threaded_stop},
      &scheduler);
  Counts counts;
  auto t = task(r, s, &counts, yielding);
  CHECK(corbo_task_spawn(t));
  CHECK(join_to(t, s, out));
  corbo_runtime_close(r);
  CHECK(scheduler.exited);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
static void contention() {
  auto r = corbo_runtime_open(config(4));
  auto s = corbo_stack_open(1u << 22);
  auto out = corbo_stack_reserve(s, 8, 8, 0);
  Counts counts;
  std::vector<CorboTask> tasks;
  for (int i = 0; i < 200; ++i) {
    auto t = task(r, s, &counts, yielding);
    tasks.push_back(t);
    CHECK(corbo_task_spawn(t));
  }
  std::vector<std::thread> wakers;
  for (int i = 0; i < 4; ++i)
    wakers.emplace_back([&] {
      for (auto t : tasks)
        for (int j = 0; j < 20; ++j)
          corbo_wake(t);
    });
  for (auto &thread : wakers)
    thread.join();
  for (auto t : tasks)
    CHECK(join_to(t, s, out));
  CHECK(counts.polls == 800 && counts.takes == 200 && counts.drops == 200);
  corbo_runtime_close(r);
  corbo_stack_release(s, out);
  corbo_stack_close(s);
}
static void trace() {
  auto s = corbo_stack_open(1u << 24);
  auto page = corbo_stack_info(s).page_size;
  std::printf("page %llu\n", (unsigned long long)page);
  auto print = [&] {
    auto i = corbo_stack_info(s);
    std::printf("%llu %llu\n", (unsigned long long)i.cursor,
                (unsigned long long)i.committed_bytes);
  };
  auto mark = corbo_stack_mark(s);
  auto a = corbo_stack_reserve(s, 24, 8, 0);
  print();
  auto b = corbo_stack_reserve(s, 3 * page, page, page);
  print();
  auto c = corbo_stack_reserve(s, page, page, 0);
  print();
  corbo_address_access(s, a, 8, 8, 8);
  print();
  corbo_address_access(s, c, 0, 1, 1);
  print();
  corbo_stack_release(s, a);
  print();
  corbo_stack_release(s, c);
  print();
  corbo_stack_release(s, b);
  print();
  corbo_stack_reset(s, mark);
  print();
  corbo_stack_reclaim(s);
  print();
  corbo_stack_close(s);
}
static void shared_runtime() {
  const auto baseline = corbo_memory_stats();
  auto& process = corbo::runtime;
  process.boot(config(1), 256);
  auto home = process.current().context;
  CHECK(!home.execution && home.region_size == 256);
  CHECK(corbo_stack_info(home.workspace).committed_bytes == 0);
  {
    auto number = process.create<int64_t>(40);
    auto values = process.create<corbo::Vector<int64_t>>();
    values.push(number.load() + 2);
    CHECK(values.capacity() == 32 && values.index(0).load() == 42);
    CHECK(!process.current().context.execution);
    auto* other = corbo_stack_open(4096);
    {
      corbo::detail::Workspace outer(other, 128);
      CHECK(process.stack() == other);
      {
        corbo::detail::Workspace inner(home.workspace, 64);
        CHECK(process.current().context.region_size == 64);
        CHECK(process.stack() == home.workspace);
      }
      CHECK(process.stack() == other && process.current().context.region_size == 128);
      CHECK(number.binding().stack == home.workspace && number.load() == 40);
    }
    corbo_stack_close(other);
  }
  CHECK(process.stack() == home.workspace && !corbo_stack_info(home.workspace).cursor);

  const auto reserved = corbo_memory_stats().reserved;
  std::atomic<int> ready{0};
  CorboRuntime* executors[2]{};
  CorboStack* stacks[2]{};
  auto enter = [&](int i) {
    auto value = process.create<uint32_t>(i + 1);
    auto context = process.current().context;
    stacks[i] = context.workspace;
    CHECK(stacks[i] != home.workspace && stacks[i] == value.binding().stack);
    CHECK(context.config == home.config && context.region_size == 256);
    CHECK(corbo_stack_info(stacks[i]).capacity == home.config->datastack_capacity);
    ++ready;
    while (ready.load() != 2) std::this_thread::yield();
    CHECK(stacks[0] != stacks[1]);
    executors[i] = process.execution();
    CHECK(process.stack() == stacks[i]);
  };
  std::thread first(enter, 0), second(enter, 1);
  first.join();
  second.join();
  CHECK(corbo_memory_stats().reserved == reserved);
  auto* executor = process.execution();
  CHECK(executor && executors[0] == executor && executors[1] == executor);

  // Result extraction and cleanup can run on the joining thread. They
  // temporarily select the task workspace, even when the joiner owns one.
  int took = 0, dropped = 0;
  struct Probe { int* took; int* dropped; };
  const CorboTaskCallbacks callbacks{
    [](void*, CorboContext* ctx) {
      CHECK(corbo::runtime.stack() == ctx->stack);
      return CORBO_READY;
    },
    [](void* raw, CorboContext* ctx, CorboTaskResult* out) {
      CHECK(corbo::runtime.stack() == ctx->stack);
      ++*static_cast<Probe*>(raw)->took;
      *out = {};
    },
    [](void* raw, CorboContext* ctx, CorboDropReason reason) {
      CHECK(corbo::runtime.stack() == (ctx->stack ? ctx->stack : ctx->frame_stack));
      CHECK(reason == CORBO_DROP_CONSUMED || reason == CORBO_DROP_UNSTARTED);
      ++*static_cast<Probe*>(raw)->dropped;
    }
  };
  auto probe = [&] {
    auto addr = corbo_stack_reserve(home.workspace, sizeof(Probe), alignof(Probe), 0);
    ::new (corbo_address_access(home.workspace, addr, 0, sizeof(Probe), alignof(Probe)))
        Probe{&took, &dropped};
    return corbo_task_create(executor, home.workspace, addr, callbacks, {1, 1});
  };
  corbo_task_drop(probe());
  auto ready_task = probe();
  CHECK(corbo_task_spawn(ready_task));
  CorboTaskResult result{};
  CHECK(corbo_task_join(ready_task, &result));
  CHECK(took == 1 && dropped == 2 && process.stack() == home.workspace);

  // The host no longer has a handle. The last callback must still be able
  // to allocate in its task workspace while explicit shutdown drains it.
  Counts counts;
  auto pending = task(executor, home.workspace, &counts, [](void* raw, CorboContext* ctx) {
    CHECK(corbo::runtime.stack() == ctx->stack && ctx->stack != ctx->frame_stack);
    CHECK(corbo::runtime.execution() == ctx->task.runtime);
    if (!frame(raw,ctx)->pc) std::this_thread::sleep_for(10ms);
    auto n = corbo::runtime.create<int32_t>(42);
    CHECK(n.binding().stack == ctx->stack && n.load() == 42);
    return yielding(raw, ctx);
  });
  CHECK(corbo_task_spawn(pending));
  corbo_task_drop(pending);
  process.shutdown();
  CHECK(counts.polls == 4 && counts.drops == 1 && counts.takes == 0);
  CHECK(corbo_memory_stats().reserved == baseline.reserved);
}

static void fatal(const char *which) {
  if (!std::strncmp(which, "boot-", 5)) {
    auto& process = corbo::runtime;
    if (!std::strcmp(which, "boot-before")) (void)process.current();
    if (!std::strcmp(which, "boot-abi")) process.boot({0, 0, 0});
    process.boot(config());
    if (!std::strcmp(which, "boot-twice")) process.boot(config());
    if (!std::strcmp(which, "boot-foreign"))
      std::thread([&] { process.shutdown(); }).join();
    if (!std::strcmp(which, "boot-active-thread")) {
      std::atomic<bool> attached{false};
      std::thread foreign([&] {
        (void)process.stack();
        attached = true;
        while (attached.load()) std::this_thread::yield();
      });
      while (!attached.load()) std::this_thread::yield();
      process.shutdown();
      attached = false;
      foreign.join();
      return;
    }
    if (!std::strcmp(which, "boot-nested")) {
      corbo::detail::Workspace active(process.stack(), 0);
      process.shutdown();
    }
    process.shutdown();
    if (!std::strcmp(which, "boot-restart")) process.boot(config());
    if (!std::strcmp(which, "boot-after")) (void)process.execution();
    return;
  }
  if (!std::strncmp(which, "vector-", 7)) {
    corbo::Runtime runtime(1u << 20);
    if (!std::strcmp(which, "vector-config"))
      (void)runtime.create<corbo::Vector<uint64_t>>();
    auto v = runtime.create<corbo::Vector<uint64_t>>(8);
    if (!std::strcmp(which, "vector-empty")) v.drop_last();
    v.push(1);
    if (!std::strcmp(which, "vector-no-growth") || !std::strcmp(which, "vector-no-shrink")) {
      auto b = v.binding();
      auto current = corbo_position_binding(b.stack, b.address, 0).current;
      corbo_component_binding_set(b.stack, b.address, 0, current);
      auto part = corbo::Vector<uint64_t>::attach(b);
      if (!std::strcmp(which, "vector-no-growth")) part.push(2);
      else part.drop_last();
      std::exit(2);
    }
    if (!std::strcmp(which, "vector-index")) (void)v.index(1);
    if (!std::strcmp(which, "vector-capacity")) v.push(2);
    std::exit(2);
  }
  if (!std::strcmp(which, "reject-provider")) {
    auto r = corbo_runtime_open(config());
    auto stack = corbo_stack_open(1u << 20);
    Counts counts;
    auto h = task(r, stack, &counts, yielding);
    corbo_future_submit(h, nullptr, [](void *, CorboFutureDescriptor) { return 0u; });
  }
  auto s = corbo_stack_open(1u << 20);
  auto page = corbo_stack_info(s).page_size;
  auto a = corbo_stack_reserve(s, page, page, page);
  if (!std::strcmp(which, "bounds"))
    corbo_address_access(s, a, page, 1, 1);
  if (!std::strcmp(which, "overflow"))
    corbo_address_access(s, a, UINT64_MAX, 2, 1);
  if (!std::strcmp(which, "capacity"))
    corbo_stack_reserve(s, corbo_stack_info(s).capacity + 1, 8, 0);
  if (!std::strcmp(which, "alignment"))
    corbo_address_access(s, a, 1, 8, 8);
  if (!std::strcmp(which, "widen")) {
    auto v = corbo_address_derive(s, a, 1, 8, 1);
    corbo_address_derive(s, v, 0, 9, 1);
  }
  if (!std::strcmp(which, "stale")) {
    corbo_stack_release(s, a);
    corbo_address_access(s, a, 0, 1, 1);
  }
  if (!std::strcmp(which, "dead-interior")) {
    auto part = corbo_address_derive(s, a, 1, 2, 1);
    corbo_stack_reserve(s, 8, 8, 0);
    corbo_stack_release(s, a);
    corbo_address_check(s, part, 0, 1, 1);
  }
  if (!std::strcmp(which, "release-view"))
    corbo_stack_release(s, corbo_address_derive(s, a, 0, page - 1, page));
  if (!std::strcmp(which, "foreign")) {
    auto other = corbo_stack_open(4096);
    corbo_address_check(other, a, 0, 1, 1);
  }
  if (!std::strcmp(which, "native-mark-order")) {
    auto mark = corbo_stack_mark(s);
    corbo_stack_mark(s);
    corbo_stack_leave(s, mark);
  }
  if (!std::strcmp(which, "native-foreign-mark")) {
    auto other = corbo_stack_open(4096);
    corbo_stack_leave(other, corbo_stack_mark(s));
  }
  if (!std::strcmp(which, "live-reset")) {
    auto mark = corbo_stack_mark(s);
    corbo_stack_reserve(s, 8, 8, 0);
    corbo_stack_reset(s, mark);
  }
  if (!std::strcmp(which, "mark-order")) {
    auto mark = corbo_stack_mark(s);
    corbo_stack_mark(s);
    corbo_stack_reset(s, mark);
  }
  if (!std::strcmp(which, "pin")) {
    corbo_address_pin(s, a);
    corbo_stack_release(s, a);
  }
  if (!std::strcmp(which, "guard")) {
    auto p =
        static_cast<volatile uint8_t *>(corbo_address_access(s, a, 0, 1, 1));
    p[page] = 1;
  }
  if (!std::strncmp(which,"position-",9)) {
    auto* host=corbo_stack_open(4096);
    auto holder=corbo_stack_reserve(host,16,8,0);
    auto empty=corbo_address_derive(s,a,0,0,8);
    corbo_position_binding_set(host,holder,0,{{s,empty},{s,a}});
    if(!std::strcmp(which,"position-underflow")) {
      corbo_position_shrink(host,holder,0,1);
    }
    if(!std::strcmp(which,"position-wrong-slot")) {
      auto wrong = corbo_address_derive(s,a,8,8,8);
      corbo_reserve_item_region(s,wrong,128,8,0);
    }
    if(!std::strcmp(which,"position-no-growth")) {
      corbo_position_binding_set(host,holder,0,{{s,empty},{}});
      corbo_position_prepare(host,holder,0,1,1);
    }
    if(!std::strcmp(which,"position-import-no-growth")) {
      auto word=corbo_address_export(s,empty);
      auto imported=corbo_address_import(s,word,0,8);
      corbo_component_binding_set(host,holder,0,{s,imported});
      corbo_position_prepare(host,holder,0,1,1);
    }
    if(!std::strcmp(which,"position-capacity")) {
      corbo_position_binding_set(host,holder,0,{{s,a},{s,a}});
      corbo_position_prepare(host,holder,0,1,1);
    }
    if(!std::strcmp(which,"position-overflow")) {
      auto prefix=corbo_address_derive(s,a,0,8,8);
      corbo_position_binding_set(host,holder,0,{{s,prefix},{s,a}});
      corbo_position_prepare(host,holder,0,UINT64_MAX,1);
    }
    if(!std::strcmp(which,"position-alignment")) {
      auto prefix=corbo_address_derive(s,a,0,1,1);
      corbo_position_binding_set(host,holder,0,{{s,prefix},{s,a}});
      corbo_position_prepare(host,holder,0,8,8);
    }
    if(!std::strcmp(which,"position-offset")) {
      auto shifted=corbo_address_derive(s,a,1,1,1);
      corbo_position_binding_set(host,holder,0,{{s,shifted},{s,a}});
    }
    if(!std::strcmp(which,"position-limit")) {
      auto limit=corbo_address_derive(s,a,0,8,8);
      auto too_large=corbo_address_derive(s,a,0,16,8);
      corbo_position_binding_set(host,holder,0,{{s,empty},{s,limit}});
      corbo_position_commit(host,holder,0,{s,too_large});
    }
    if(!std::strcmp(which,"position-shrink-limit")) {
      auto limit=corbo_address_derive(s,a,0,8,8);
      auto larger=corbo_address_derive(s,a,0,16,8);
      corbo_position_binding_set(host,holder,0,{{s,larger},{s,limit}});
    }
    if(!std::strcmp(which,"position-revoked")) {
      auto prepared=corbo_position_prepare(host,holder,0,8,8);
      corbo_component_binding_set(host,holder,0,{s,empty});
      corbo_position_commit(host,holder,0,prepared);
    }
    if(!std::strcmp(which,"position-descriptor-stale")) {
      corbo_stack_release(host,holder);
      corbo_stack_reserve(host,16,8,0);
      corbo_position_prepare(host,holder,0,1,1);
    }
    if(!std::strcmp(which,"position-foreign")) {
      auto other=corbo_stack_reserve(host,8,8,0);
      corbo_position_binding_set(host,holder,0,{{host,other},{s,a}});
    }
    if(!std::strcmp(which,"position-nonadjacent"))
      corbo_position_commit(host,holder,0,{s,corbo_address_derive(s,a,8,8,8)});
    if(!std::strcmp(which,"position-foreign-prepared"))
      corbo_position_commit(host,holder,0,{host,corbo_stack_reserve(host,8,8,0)});
    if(!std::strcmp(which,"position-duplicate")) {
      auto cell=corbo_position_prepare(host,holder,0,8,8);
      corbo_position_commit(host,holder,0,cell);
      corbo_position_commit(host,holder,0,cell);
    }
    if(!std::strcmp(which,"position-empty"))corbo_position_prepare(host,holder,0,0,1);
    if(!std::strcmp(which,"position-stale")) {
      corbo_stack_release(s,a);
      auto replacement=corbo_stack_reserve(s,page,page,page);
      CHECK(corbo_address_info(s,replacement).offset==0);
      corbo_position_prepare(host,holder,0,1,1);
    }
    if(!std::strcmp(which,"position-static")) {
      static const unsigned char literal[]={1,2,3};
      auto read=corbo_address_static(literal,3,1);
      corbo_position_binding_set(host,holder,0,{{nullptr,read},{nullptr,read}});
    }
  }
  auto r = corbo_runtime_open(config());
  if (!std::strcmp(which,"abi")) {
    auto old=config();--old.abi_version;corbo_runtime_open(old);
  }
  Counts counts;
  auto t = task(r, s, &counts, yielding, false);
  if (!std::strcmp(which, "send"))
    corbo_task_spawn(t);
  if (!std::strcmp(which, "double-drop")) {
    corbo_task_drop(t);
    corbo_task_drop(t);
  }
  if (!std::strcmp(which, "live-shutdown"))
    corbo_runtime_close(r);
  if (!std::strcmp(which, "late-scheduler")) {
    auto out = corbo_stack_reserve(s, 8, 8, 0);
    block_on_to(t, s, out);
    Custom c;
    corbo_runtime_set_scheduler(r, custom(), &c);
  }
  std::fprintf(stderr, "fatal scenario did not fail: %s\n", which);
  std::exit(2);
}
static void static_datastack() {
  static_assert(sizeof(CorboStaticAddress) == 16);
  static unsigned cleaned = 0;
  static_assert(std::is_const_v<decltype(CorboStaticAddress::slot)>);
  static_assert(std::is_const_v<decltype(CorboStaticAddress::generation)>);
  auto before = corbo_memory_stats();
  auto reserve = [](uint64_t size) {
    auto *caller = corbo_stack_open(65536);
    CorboAddress root{};
    auto *home = corbo_static_reserve(caller, size, 8, 16, &root);
    corbo_stack_close(caller);
    return CorboBinding{home, root};
  };
  auto target = reserve(8);
  static const CorboStaticAddress first = corbo_static_publish(target, [](CorboBinding value, uint64_t capacity) noexcept {
    CHECK(!corbo_static_resolve(first).stack && !corbo_static_free(first));
    CHECK(capacity == 32 && value.address.end - value.address.start == 8);
    ++cleaned;
  }, 32);
  CHECK(!corbo_static_resolve({UINT64_MAX, 0}).stack);
  CHECK(corbo_static_resolve(first).stack == target.stack);
  const auto handle = corbo::StaticAddress<uint64_t>::load(&first);
  static_assert(!std::is_copy_assignable_v<corbo::StaticAddress<uint64_t>>);
  static_assert(std::is_trivially_copyable_v<corbo::StaticAddress<uint64_t>>);
  CHECK(corbo::resolve(handle).stack == target.stack);
  std::thread worker([handle] { CHECK(corbo::free(handle)); });
  worker.join();
  CHECK(cleaned == 1 && !corbo_static_resolve(first).stack);
  auto second = corbo_static_publish(reserve(64), nullptr, 0);
  CHECK(second.slot == first.slot && second.generation != first.generation);
  CHECK(!corbo_static_resolve(first).stack && !corbo_static_free(first));
  CHECK(corbo_static_resolve(second).stack && corbo_static_free(second));
  CHECK(!corbo_static_free(second));
  CHECK(corbo_memory_stats().reserved == before.reserved);
}

int main(int argc, char **argv) {
#ifndef _WIN32
  rlimit core{0, 0};
  setrlimit(RLIMIT_CORE, &core);
#endif
  if (argc == 3 && !std::strcmp(argv[1], "--fatal")) {
    fatal(argv[2]);
    return 2;
  }
  if (argc == 2 && !std::strcmp(argv[1], "--trace")) {
    trace();
    return 0;
  }
  CHECK(corbo_runtime_abi_version() == CORBO_RUNTIME_ABI_VERSION);
  auto run = [](const char *name, void (*fn)()) {
    if (std::getenv("CORBO_RUNTIME_TRACE")) {
      std::fprintf(stderr, "running %s\n", name);
      std::fflush(stderr);
    }
    fn();
  };
  run("static-datastack", static_datastack);
  run("memory", memory);
  run("component-operands",component_operands);
  run("positions",positions);
  run("native-scopes",native_scopes);
  run("vectors", vectors);
  run("local-cleanup", local_cleanup);
  run("physical-reclamation", physical_reclamation);
  run("surviving-item-region",surviving_item_region);
  run("nested-regions",nested_regions);
  run("synchronization",synchronization);
  run("providers", providers);
  run("independent-segments", independent_segments);
  run("execution", execution);
  run("stable-result",stable_result_binding);
  run("blocking", blocking_isolation);
  run("offload-lifetime", offload_lifetime);
  run("nested", nested);
  run("bound-execution", bound_execution);
  run("completion", completion_wait);
  run("suspended", suspended_destruction);
  run("replacement", replacement);
  run("registered-worker", registered_scheduler_worker);
  run("contention", contention);
  run("shared-runtime", shared_runtime);
  std::puts("native runtime tests passed");
  return 0;
}
