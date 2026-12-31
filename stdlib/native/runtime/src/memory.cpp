#include "internal.hpp"
#include <tuple>
struct CorboStack {
  std::mutex lock;
  uint8_t *base;
  const uint64_t id = corbo::identity();
  uint64_t capacity, mapped, page, cursor = 0, committed = 0;
  uint64_t serial = 0, live = 0, mark = 0, floor = 0;
  uint64_t reclaim_threshold = 0;
  // Only planned independent segments carry a root and lifetime count.
  CorboAddress independent{};
  std::atomic<uint64_t> holds{0};
  // Only dead intervals waiting for a later release. No interior reuse.
  std::map<uint64_t, uint64_t> deferred;
  // Only explicit task pins and original sequence growth authority survive
  // across runtime operations. Ordinary roots and views have no entry.
  struct Lease {
    uint64_t pins = 0;
    bool growing = false;
    uint64_t unused = 0, limit = 0;
    // Only providers constructing nested regions use this list. Offsets
    // are monotonically increasing, including multiple fields in one slot.
    std::vector<std::pair<uint64_t,CorboAddress>> children;
  };
  std::map<uint64_t, Lease> leases;
  // Reservation, absolute byte position and concrete target. Ordinary
  // inline values never allocate a record here.
  std::map<std::tuple<uint64_t,uint64_t,uint64_t>,CorboOperand> bindings;
  // Current bounds use the ordinary binding table; only original growth
  // authority is additional metadata, never another mutable copy of current.
  std::map<std::pair<uint64_t,uint64_t>,CorboBinding> growth_limits;
  /* Sparse, coalesced accessible page ranges. Never a bitmap of virtual
   * capacity. */
  std::map<uint64_t, uint64_t> pages;
  std::map<std::tuple<uint64_t, uint64_t, uint64_t>, CorboAddress> links;
};
namespace {
using namespace corbo;
// Sampled independently. No per-reservation registry or stack walk.
std::atomic<uint64_t> reserved_bytes{0}, committed_bytes{0}, occupied_bytes{0};
CorboStack* static_storage() {
  static CorboStack literals{};
  return &literals;
}
CorboStack* storage(CorboStack* s,CorboAddress a) {
  if (s && a.stack == s->id) return s;
  auto* literals = static_storage();
  if (a.stack != literals->id) fail("foreign datastack address");
  return literals;
}
const uint8_t* base(CorboStack* s,CorboAddress a) {
  return s == static_storage() ? reinterpret_cast<const uint8_t*>(a.slot) : s->base;
}
void validate(CorboStack *s, CorboAddress a) {
  if (!s || a.stack != s->id || !a.slot)
    fail("foreign datastack address");
  if (a.start > a.end || !power2(a.alignment))
    fail("invalid bounded address");
  if (s == static_storage()) return;
  if (a.rewind > a.start || a.rewind >= s->cursor || a.end > s->cursor)
    fail("address outside active datastack");
  if (!s->deferred.empty()) {
    auto next = s->deferred.upper_bound(a.rewind);
    if (next != s->deferred.begin() && std::prev(next)->second > a.rewind)
      fail("released storage");
  }
}
uint64_t check(CorboStack *s, CorboAddress a, uint64_t offset, uint64_t size,
               uint64_t alignment) {
  validate(s, a);
  if (add(offset, size) > a.end - a.start)
    fail("address out of bounds");
  auto at = a.start + offset;
  if (!power2(alignment) || (uintptr_t(base(s,a)) + at) % alignment)
    fail("misaligned address");
  return at;
}
void committed(CorboStack *s, uint64_t start, uint64_t end) {
  if (start == end)
    return;
  uint64_t lo = start & ~(s->page - 1), hi = aligned(end, s->page), at = lo;
  auto it = s->pages.lower_bound(lo);
  if (it != s->pages.begin()) {
    auto previous = std::prev(it);
    if (previous->second >= lo)
      it = previous;
  }
  if (it != s->pages.end() && it->first <= lo && hi <= it->second)
    return;
  std::vector<std::pair<uint64_t, uint64_t>> gaps;
  for (auto scan = it; scan != s->pages.end() && scan->first <= hi; ++scan) {
    if (scan->first > at)
      gaps.push_back({at, std::min(scan->first, hi)});
    at = std::max(at, scan->second);
    if (at >= hi)
      break;
  }
  if (at < hi)
    gaps.push_back({at, hi});
  for (auto gap : gaps) {
    commit(s->base, gap.first, gap.second - gap.first);
    s->committed = add(s->committed, gap.second - gap.first);
    committed_bytes.fetch_add(gap.second - gap.first, std::memory_order_relaxed);
  }
  while (it != s->pages.end() && it->first <= hi) {
    lo = std::min(lo, it->first);
    hi = std::max(hi, it->second);
    it = s->pages.erase(it);
  }
  s->pages.emplace(lo, hi);
}
uint64_t decommitted(CorboStack *s, uint64_t start, uint64_t end) {
  auto lo = aligned(start, s->page), hi = end & ~(s->page - 1);
  if (lo >= hi)
    return 0;
  uint64_t bytes = 0;
  std::vector<std::pair<uint64_t, uint64_t>> keep;
  auto it = s->pages.lower_bound(lo);
  if (it != s->pages.begin())
    --it;
  while (it != s->pages.end() && it->first < hi) {
    auto a = it->first, b = it->second;
    if (b <= lo) {
      ++it;
      continue;
    }
    auto x = std::max(a, lo), y = std::min(b, hi);
    decommit(s->base, x, y - x);
    bytes = add(bytes, y - x);
    if (a < x)
      keep.push_back({a, x});
    if (y < b)
      keep.push_back({y, b});
    it = s->pages.erase(it);
  }
  for (auto range : keep)
    s->pages.emplace(range);
  s->committed -= bytes;
  committed_bytes.fetch_sub(bytes, std::memory_order_relaxed);
  return bytes;
}
} // namespace
extern "C" CorboMemoryStats corbo_memory_stats() noexcept {
  return {reserved_bytes.load(std::memory_order_relaxed),
          committed_bytes.load(std::memory_order_relaxed),
          occupied_bytes.load(std::memory_order_relaxed)};
}
extern "C" uint32_t corbo_runtime_abi_version() noexcept try {
  return CORBO_RUNTIME_ABI_VERSION;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboStack *corbo_stack_open(uint64_t capacity) noexcept try {
  auto s = new CorboStack{};
  s->page = corbo::page_size();
  s->capacity = capacity ? capacity : corbo::default_capacity();
  s->mapped = corbo::add(corbo::aligned(s->capacity, s->page),
                         s->page); /* final OS guard */
  s->base = corbo::map(s->mapped);
  reserved_bytes.fetch_add(s->capacity, std::memory_order_relaxed);
  return s;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_stack_close(CorboStack *s) noexcept try {
  if (!s)
    return;
  {
    std::lock_guard<std::mutex> guard(s->lock);
    if (s->live)
      corbo::fail("closing live datastack");
    corbo::unmap(s->base, s->mapped);
    reserved_bytes.fetch_sub(s->capacity, std::memory_order_relaxed);
    committed_bytes.fetch_sub(s->committed, std::memory_order_relaxed);
  }
  delete s;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboAddress corbo_stack_reserve(CorboStack *s, uint64_t size,
                                            uint64_t alignment,
                                            uint64_t tail) noexcept try {
  if (!s)
    corbo::fail("null datastack");
  std::lock_guard<std::mutex> guard(s->lock);
  auto absolute =
      corbo::aligned(corbo::add(uintptr_t(s->base), s->cursor), alignment);
  auto start = absolute - uintptr_t(s->base), usable = corbo::add(start, size);
  auto end = corbo::add(start, std::max(uint64_t(1), corbo::add(size, tail)));
  if (end > s->capacity)
    corbo::fail("datastack capacity exceeded");
  if (tail)
    decommitted(s, usable, end);
  const auto rewind = s->cursor;
  s->serial = corbo::add(s->serial, 1);
  ++s->live;
  occupied_bytes.fetch_add(size, std::memory_order_relaxed);
  s->cursor = end;
  return {s->id, s->serial, start, usable, alignment, rewind, end};
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboAddress corbo_address_derive(CorboStack *s, CorboAddress a,
                                             uint64_t offset, uint64_t size,
                                             uint64_t alignment) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  const auto at = check(s, a, offset, size, alignment);
  // A result binding can be re-derived at its exact original extent. Once
  // narrowed, no descendant can recover whole-reservation release authority.
  const auto top = offset == 0 && size == a.end - a.start ? a.top : 0;
  return {a.stack, a.slot, at, at + size, alignment, a.rewind, top};
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboAddressInfo corbo_address_info(CorboStack *s,
                                               CorboAddress a) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  validate(s, a);
  return {a.start, a.end - a.start, a.alignment};
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_address_check(CorboStack *s, CorboAddress a,
                                    uint64_t offset, uint64_t size,
                                    uint64_t alignment) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  check(s, a, offset, size, alignment);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void *corbo_address_access(CorboStack *s, CorboAddress a,
                                      uint64_t offset, uint64_t size,
                                      uint64_t alignment) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  auto at = check(s, a, offset, size, alignment);
  if(s==static_storage())corbo::fail("write access to immutable static storage");
  committed(s, at, corbo::add(at, size));
  return s->base + at;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void *corbo_address_pointer(CorboStack *s, CorboAddress a,
                                       uint64_t offset, uint64_t size,
                                       uint64_t alignment) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  auto at=check(s,a,offset,size,alignment);
  return const_cast<uint8_t*>(base(s,a)+at);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint64_t corbo_address_export(CorboStack *s, CorboAddress a) noexcept
    try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  validate(s, a);
  auto word = uint64_t(uintptr_t(base(s,a) + a.start));
  s->links[{word, a.end - a.start, a.alignment}] = a;
  return word;
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboAddress corbo_address_import(CorboStack *s, uint64_t word,
                                             uint64_t size,uint64_t alignment) noexcept try {
  CorboAddress result{};
  {
    std::lock_guard<std::mutex> guard(s->lock);
    auto it=s->links.find({word,size,alignment});
    if(it!=s->links.end())result=it->second;
  }
  if(!result.stack) {
    auto* literals=static_storage();std::lock_guard<std::mutex> guard(literals->lock);
    auto it=literals->links.find({word,size,alignment});
    if(it==literals->links.end())corbo::fail("unknown bounded component link");
    result=it->second;
  }
  corbo_address_check(s,result,0,size,alignment);return result;
} catch (...) {corbo::fail("native runtime exception");}
extern "C" CorboAddress corbo_address_static(const void* data,uint64_t size,uint64_t alignment) noexcept try {
  using namespace corbo;
  if(!data || !power2(alignment) || uintptr_t(data)%alignment)fail("invalid static address");
  (void)add(uint64_t(uintptr_t(data)),size);
  auto* s=static_storage();std::lock_guard<std::mutex> guard(s->lock);
  auto key=std::make_tuple(uint64_t(uintptr_t(data)),size,alignment);
  auto previous=s->links.find(key);if(previous!=s->links.end())return previous->second;
  CorboAddress address{s->id,uint64_t(uintptr_t(data)),0,size,alignment,0,0};
  s->links.emplace(key,address);
  return address;
} catch (...) {corbo::fail("native runtime exception");}
extern "C" const void* corbo_address_read(CorboStack* s,CorboAddress a,uint64_t offset,uint64_t size,uint64_t alignment) noexcept try {
  s=storage(s,a);std::lock_guard<std::mutex> guard(s->lock);
  auto at=check(s,a,offset,size,alignment);
  if(s!=static_storage())committed(s,at,corbo::add(at,size));
  return base(s,a)+at;
} catch (...) {corbo::fail("native runtime exception");}

static uint64_t cell_position(CorboStack* s,CorboAddress a,CorboCell cell) {
  return check(s,a,cell.offset,cell.key ? cell.size : 8,cell.key ? cell.align : 8);
}

extern "C" void corbo_cell_set(CorboStack* s,CorboAddress a,CorboCell cell,CorboOperand source) noexcept try {
  if(source.is_constant) {
    if(source.stack || !corbo::empty_address(source.address))
      corbo::fail("invalid constant operand");
  } else if(source.stack || source.address.stack) {
    source.stack=storage(source.stack,source.address);
    corbo_address_check(source.stack,source.address,0,cell.size,cell.align);
  } else if(!cell.key || !corbo::empty_address(source.address)) {
    corbo::fail("invalid component binding");
  }
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  const auto at=cell_position(s,a,cell);
  if(s==static_storage())corbo::fail("static binding mutation");
  // Only an exact view of this live slot can be reconstructed from its
  // parent. A matching numerical pointer alone cannot establish that.
  if(cell.key && source.stack==s && source.address.slot==a.slot) {
    const auto& original=source.address;
    if(original.start==at && original.end-at==cell.size) {
      source.stack=nullptr;
      source.address={};
    }
  }
  const auto key=std::make_tuple(a.slot,at,cell.key);
  source.reserved=0;
  if(!source.stack && !source.is_constant)
    s->bindings.erase(key);
  else
    s->bindings[key]=source;
  if(!cell.key)s->growth_limits.erase({a.slot,at});
} catch (...) {corbo::fail("native runtime exception");}

extern "C" CorboOperand corbo_cell_get(CorboStack* s,CorboAddress a,CorboCell cell) noexcept try {
  s=storage(s,a);
  CorboOperand result{};
  {
    std::lock_guard<std::mutex> guard(s->lock);
    auto at=cell_position(s,a,cell);
    auto found=s->bindings.find({a.slot,at,cell.key});
    if(found!=s->bindings.end())result=found->second;
  }
  if(result.stack)corbo_address_check(result.stack,result.address,0,cell.size,cell.align);
  return result;
} catch (...) {corbo::fail("native runtime exception");}

extern "C" void corbo_component_operand_set(CorboStack* s,CorboAddress a,uint64_t link,CorboOperand source) noexcept {
  corbo_cell_set(s,a,{0,link,0,1},source);
}
extern "C" CorboOperand corbo_component_operand(CorboStack* s,CorboAddress a,uint64_t link,uint64_t size,uint64_t alignment) noexcept {
  return corbo_cell_get(s,a,{0,link,size,alignment});
}
extern "C" void corbo_component_binding_set(CorboStack* s,CorboAddress a,uint64_t link,CorboBinding source) noexcept {
  corbo_component_operand_set(s,a,link,CorboOperand{source.stack,source.address,0,0,0});
}
extern "C" CorboBinding corbo_component_binding(CorboStack* s,CorboAddress a,uint64_t link,uint64_t size,uint64_t alignment) noexcept {
  auto value=corbo_component_operand(s,a,link,size,alignment);return {value.stack,value.address};
}
extern "C" void corbo_component_clear(CorboStack* s,CorboAddress a,uint64_t link) noexcept try {
  s=storage(s,a);std::lock_guard<std::mutex> guard(s->lock);auto at=check(s,a,link,8,8);
  if(s==static_storage())corbo::fail("static component mutation");
  s->bindings.erase({a.slot,at,0});s->growth_limits.erase({a.slot,at});
} catch (...) {corbo::fail("native runtime exception");}
namespace corbo {
void *pointer(CorboStack *s, CorboAddress a) {
  return corbo_address_pointer(s, a, 0, 0, 1);
}
} // namespace corbo
extern "C" void corbo_address_pin(CorboStack *s, CorboAddress a) noexcept try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  validate(s, a);
  auto &pins = s->leases[a.slot].pins;
  pins = corbo::add(pins, 1);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_address_unpin(CorboStack *s, CorboAddress a) noexcept
    try {
  s=storage(s,a);
  std::lock_guard<std::mutex> guard(s->lock);
  validate(s, a);
  auto lease = s->leases.find(a.slot);
  if (lease == s->leases.end() || !lease->second.pins)
    corbo::fail("unbalanced address unpin");
  if (!--lease->second.pins && !lease->second.growing && lease->second.children.empty())
    s->leases.erase(lease);
} catch (...) {
  corbo::fail("native runtime exception");
}
namespace {
// Called with the workspace lock held. The page map already excludes
// virtual gaps and guards. Inspect only the backed suffix, stopping as
// soon as enough pages qualify. Never count the live boundary page.
void reclaim_if_due(CorboStack *s) {
  if (s->pages.empty() || s->committed < s->reclaim_threshold) return;
  const auto lo = aligned(s->cursor, s->page);
  if (s->pages.rbegin()->second <= lo) return;
  auto remaining = s->reclaim_threshold;
  for (auto it = s->pages.rbegin(); remaining && it != s->pages.rend(); ++it) {
    if (it->second <= lo) break;
    const auto bytes = it->second - std::max(lo, it->first);
    remaining -= std::min(bytes, remaining);
  }
  if (!remaining) decommitted(s, lo, s->mapped - s->page);
}

// The only cursor retreat, shared by top release and mark closure. A
// mark can split a dead suffix. Leave the protected part for its parent.
void rewind_suffix(CorboStack *s, uint64_t next) {
  const auto previous = s->cursor;
  if (!s->deferred.empty() && next > s->floor) {
    auto last = std::prev(s->deferred.end());
    if (last->second == next) {
      next = std::max(last->first, s->floor);
      if (last->first == next) s->deferred.erase(last);
      else last->second = next;
    }
  }
  s->cursor = next;
  // A subpage pop within the same boundary exposes no new whole page.
  if (next < previous && aligned(next, s->page) < previous) reclaim_if_due(s);
}

void retire(CorboStack *s, uint64_t begin, uint64_t end) {
  if (end == s->cursor && begin >= s->floor) {
    rewind_suffix(s, begin);
    return;
  }
  // Coalesce both neighbours so a suffix collapse always takes one step.
  auto next = s->deferred.lower_bound(begin);
  if (next != s->deferred.end() && next->first == end) {
    end = next->second;
    next = s->deferred.erase(next);
  }
  if (next != s->deferred.begin() && std::prev(next)->second == begin)
    std::prev(next)->second = end;
  else
    s->deferred.emplace_hint(next, begin, end);
}
}

// Shrinking a prefix retires the metadata for exactly the removed slots.
// Only a whole release also retires empty views at the reservation's end.
static void clear_span(CorboStack *s, CorboAddress a, bool whole) {
  auto contains = [=](uint64_t at) {
    return at < a.end || (whole && at == a.end);
  };
  auto binding = s->bindings.lower_bound({a.slot,a.start,0});
  while (binding != s->bindings.end() && std::get<0>(binding->first) == a.slot &&
         contains(std::get<1>(binding->first)))
    binding = s->bindings.erase(binding);
  auto growth = s->growth_limits.lower_bound({a.slot,a.start});
  while (growth != s->growth_limits.end() && growth->first.first == a.slot &&
         contains(growth->first.second))
    growth = s->growth_limits.erase(growth);
  // Only explicit one-word exports need revocation. An empty view at end
  // may share its numerical address with the next root.
  if (!s->links.empty()) {
    auto link = s->links.lower_bound({uintptr_t(s->base) + a.start, 0, 0});
    while (link != s->links.end() && contains(std::get<0>(link->first) - uintptr_t(s->base))) {
      if (link->second.slot == a.slot) link = s->links.erase(link);
      else ++link;
    }
  }
}

static void release_locked(CorboStack *s, CorboAddress a) {
  validate(s, a);
  if (!a.top || a.top > s->cursor || a.end > a.top || !s->live)
    corbo::fail("release requires whole reservation");
  auto charge = a.end - a.start;
  auto lease = s->leases.find(a.slot);
  if (lease != s->leases.end()) {
    charge -= lease->second.unused;
    if (lease->second.pins) corbo::fail("release of pinned storage");
    for (auto it=lease->second.children.rbegin(); it!=lease->second.children.rend(); ++it)
      release_locked(s,it->second);
    s->leases.erase(lease);
  }
  clear_span(s, a, true);
  --s->live;
  occupied_bytes.fetch_sub(charge, std::memory_order_relaxed);
  retire(s, a.rewind, a.top);
}
extern "C" void corbo_stack_release(CorboStack *s, CorboAddress a) noexcept try {
  if (s->independent.slot && a.slot == s->independent.slot) {
    auto root = s->independent;
    if (a.stack != root.stack || a.start != root.start || a.end != root.end ||
        a.top != root.top || a.rewind != root.rewind || a.alignment != root.alignment)
      corbo::fail("independent release requires whole reservation");
    corbo::release_segment(s);
    return;
  }
  std::lock_guard<std::mutex> guard(s->lock);
  release_locked(s,a);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboStack *corbo_static_reserve(CorboStack *caller, uint64_t size,
    uint64_t alignment, uint64_t tail, CorboAddress *root) noexcept {
  auto *s = corbo_stack_open(caller->capacity);
  *root = s->independent = corbo_stack_reserve(s, size, alignment, tail);
  s->holds = 1; // launching scope
  return s;
}

namespace {
// Ordinary scope reservations never enter this table. Indexes survive table
// growth; only copies of the bounded binding leave the critical section.
struct StaticSlot {
  uint64_t generation = 0;
  CorboBinding binding{}; // nonempty = Available, empty = Freed
  CorboStaticCleanup cleanup = nullptr;
  uint64_t region_size = 0;
  uint64_t next = UINT64_MAX;
};
struct StaticPool {
  std::mutex lock;
  std::vector<StaticSlot> slots;
  uint64_t head = UINT64_MAX;

  StaticSlot *find(CorboStaticAddress key) {
    if (key.slot >= slots.size()) return nullptr;
    auto &entry = slots[key.slot];
    return entry.generation == key.generation && entry.binding.stack
               ? &entry : nullptr;
  }
};
StaticPool &static_pool() {
  static StaticPool pool;
  return pool;
}
} // namespace

extern "C" CorboStaticAddress corbo_static_publish(
    CorboBinding target, CorboStaticCleanup cleanup, uint64_t region_size) noexcept try {
  if (!target.stack || !target.address.slot ||
      target.address.stack != target.stack->id ||
      target.address.slot != target.stack->independent.slot ||
      target.address.top != target.stack->independent.top ||
      target.address.start != target.stack->independent.start ||
      target.address.end != target.stack->independent.end)
    corbo::fail("static publication requires an independent root");
  auto &pool = static_pool();
  std::lock_guard<std::mutex> guard(pool.lock);
  auto index = pool.head;
  if (index == UINT64_MAX) {
    index = pool.slots.size();
    pool.slots.emplace_back();
  } else {
    pool.head = pool.slots[index].next;
  }
  auto &entry = pool.slots[index];
  entry.binding = target;
  entry.cleanup = cleanup;
  entry.region_size = region_size;
  return {index, ++entry.generation};
} catch (...) {
  corbo::fail("static allocation table exhausted");
}

extern "C" CorboBinding corbo_static_resolve(CorboStaticAddress key) noexcept {
  auto &pool = static_pool();
  std::lock_guard<std::mutex> guard(pool.lock);
  auto *entry = pool.find(key);
  return entry ? entry->binding : CorboBinding{};
}

extern "C" int corbo_static_free(CorboStaticAddress key) noexcept {
  auto &pool = static_pool();
  StaticSlot saved;
  {
    std::lock_guard<std::mutex> guard(pool.lock);
    auto *entry = pool.find(key);
    if (!entry) return 0;
    saved = *entry;
    entry->binding = {};
    entry->cleanup = nullptr;
  }
  // Typed cleanup can re-enter the allocator. Never hold the table lock
  // across user code, and do not recycle the slot until cleanup finishes.
  if (saved.cleanup) saved.cleanup(saved.binding, saved.region_size);
  corbo_stack_release(saved.binding.stack, saved.binding.address);
  if (key.generation != UINT64_MAX) {
    std::lock_guard<std::mutex> guard(pool.lock);
    pool.slots[key.slot].next = pool.head;
    pool.head = key.slot;
  }
  return 1;
}

bool corbo::retain_segment(CorboStack *s, std::vector<CorboStack *> &held) {
  if (!s || !s->independent.slot) return false;
  // Only external component bindings require another hold. Inline fields,
  // narrowed views and multiple captures share the original segment.
  if (std::find(held.begin(), held.end(), s) != held.end()) return true;
  held.push_back(s);
  ++s->holds;
  std::vector<CorboStack *> dependencies;
  {
    std::lock_guard<std::mutex> guard(s->lock);
    for (auto &entry : s->bindings)
      if (auto *other = entry.second.stack; other && other != s)
        dependencies.push_back(other);
  }
  for (auto *other : dependencies) retain_segment(other, held);
  return true;
}

void corbo::release_segment(CorboStack *s) {
  if (--s->holds) return;
  {
    std::lock_guard<std::mutex> guard(s->lock);
    release_locked(s, s->independent);
  }
  corbo_stack_close(s);
}

extern "C" CorboMark corbo_stack_mark(CorboStack *s) noexcept try {
  std::lock_guard<std::mutex> guard(s->lock);
  CorboMark mark{s->id, corbo::identity(), s->mark, s->floor};
  s->mark = mark.id;
  s->floor = s->cursor;
  return mark;
} catch (...) {
  corbo::fail("native runtime exception");
}
// Only rewind_suffix() retreats the cursor. Closing a boundary removes its
// floor, so a region attached to a surviving item keeps its exact address.
static void close_mark(CorboStack *s, CorboMark mark, bool require_empty) noexcept try {
  std::lock_guard<std::mutex> guard(s->lock);
  if (mark.stack != s->id || !mark.id || s->mark != mark.id || mark.parent_floor > s->floor)
    corbo::fail("foreign or out-of-order mark");
  if (require_empty && s->cursor != s->floor)
    corbo::fail("reset across live storage");
  s->mark = mark.parent_id;
  s->floor = mark.parent_floor;
  rewind_suffix(s, s->cursor);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" void corbo_stack_reset(CorboStack *s, CorboMark mark) noexcept {
  close_mark(s, mark, true);
}
extern "C" void corbo_stack_leave(CorboStack *s, CorboMark mark) noexcept {
  close_mark(s, mark, false);
}
extern "C" void corbo_stack_set_reclaim_threshold(CorboStack *s,
                                                   uint64_t bytes) noexcept try {
  if (!s) corbo::fail("null datastack");
  std::lock_guard<std::mutex> guard(s->lock);
  s->reclaim_threshold = bytes;
  reclaim_if_due(s);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" uint64_t corbo_stack_reclaim(CorboStack *s) noexcept try {
  std::lock_guard<std::mutex> guard(s->lock);
  return decommitted(s, s->cursor, s->mapped - s->page);
} catch (...) {
  corbo::fail("native runtime exception");
}
extern "C" CorboStackInfo corbo_stack_info(CorboStack *s) noexcept try {
  std::lock_guard<std::mutex> guard(s->lock);
  return {s->capacity, s->cursor, s->page, s->committed, s->live};
} catch (...) {
  corbo::fail("native runtime exception");
}

extern "C" CorboBinding corbo_address_binding(CorboStack* s,CorboAddress a) noexcept try {
  s=storage(s,a);std::lock_guard<std::mutex> guard(s->lock);validate(s,a);return {s,a};
} catch (...) {corbo::fail("native runtime exception");}

namespace {
bool absent(CorboBinding value) {
  return !value.stack && corbo::empty_address(value.address);
}
bool same(CorboBinding a, CorboBinding b) {
  return a.stack==b.stack && a.address.stack==b.address.stack &&
      a.address.slot==b.address.slot && a.address.start==b.address.start &&
      a.address.end==b.address.end && a.address.alignment==b.address.alignment;
}
CorboPositionBinding checked_position(CorboPositionBinding value) {
  value.current=corbo_address_binding(value.current.stack,value.current.address);
  if(absent(value.growth_limit))return value;
  value.growth_limit=corbo_address_binding(value.growth_limit.stack,value.growth_limit.address);
  auto c=corbo_address_info(value.current.stack,value.current.address);
  auto g=corbo_address_info(value.growth_limit.stack,value.growth_limit.address);
  if(value.current.stack!=value.growth_limit.stack ||
      value.current.address.slot!=value.growth_limit.address.slot ||
      c.offset!=g.offset || c.size>g.size)fail("position bounds do not match growth limit");
  if (value.growth_limit.stack == static_storage())
    fail("immutable position growth limit");
  return value;
}
}

extern "C" void corbo_position_binding_set(CorboStack* s,CorboAddress holder,
    uint64_t link,CorboPositionBinding value) noexcept try {
  value=checked_position(value);
  if (auto* data = value.growth_limit.stack) {
    std::lock_guard<std::mutex> guard(data->lock);
    auto& lease = data->leases[value.growth_limit.address.slot];
    if (!lease.growing) {
      lease.growing = true;
      lease.limit = value.growth_limit.address.end;
      lease.unused = lease.limit - value.current.address.end;
      occupied_bytes.fetch_sub(lease.unused, std::memory_order_relaxed);
    }
  }
  s=storage(s,holder);std::lock_guard<std::mutex> guard(s->lock);
  auto at=check(s,holder,link,8,8);
  if(s==static_storage())fail("static position mutation");
  s->bindings[{holder.slot,at,0}]=CorboOperand{value.current.stack,value.current.address,0,0,0};
  if(absent(value.growth_limit))s->growth_limits.erase({holder.slot,at});
  else s->growth_limits[{holder.slot,at}]=value.growth_limit;
} catch (...) {corbo::fail("native runtime exception");}

extern "C" CorboPositionBinding corbo_position_binding(CorboStack* s,
    CorboAddress holder,uint64_t link) noexcept try {
  s=storage(s,holder);CorboPositionBinding result{};
  {
    std::lock_guard<std::mutex> guard(s->lock);auto at=check(s,holder,link,8,8);
    auto current=s->bindings.find({holder.slot,at,0});
    if(current==s->bindings.end() || current->second.is_constant)return {};
    result.current=CorboBinding{current->second.stack,current->second.address};
    auto growth=s->growth_limits.find({holder.slot,at});
    if(growth!=s->growth_limits.end())result.growth_limit=growth->second;
  }
  if (auto* data = result.growth_limit.stack) {
    std::lock_guard<std::mutex> guard(data->lock);
    auto lease = data->leases.find(result.growth_limit.address.slot);
    if (lease == data->leases.end() || !lease->second.growing)
      fail("released growth authority");
  }
  return checked_position(result);
} catch (...) {corbo::fail("native runtime exception");}

extern "C" CorboBinding corbo_position_prepare(CorboStack* s,CorboAddress holder,
    uint64_t link,uint64_t size,uint64_t alignment) noexcept try {
  auto position=corbo_position_binding(s,holder,link);
  if(absent(position.growth_limit))fail("position has no growth authority");
  if(!size)fail("empty position extension");
  auto current=corbo_address_info(position.current.stack,position.current.address);
  auto limit=corbo_address_info(position.growth_limit.stack,position.growth_limit.address);
  if(add(current.size,size)>limit.size)fail("region capacity exceeded");
  return {position.growth_limit.stack,corbo_address_derive(position.growth_limit.stack,
      position.growth_limit.address,current.size,size,alignment)};
} catch (...) {corbo::fail("native runtime exception");}

extern "C" CorboAddress corbo_reserve_item_region(CorboStack* s, CorboAddress slot,
    uint64_t size, uint64_t alignment, uint64_t tail) noexcept try {
  if (!s || !size || slot.end<=slot.start) fail("invalid prepared item");
  auto child=corbo_stack_reserve(s,size,alignment,tail);
  std::lock_guard<std::mutex> guard(s->lock);
  validate(s,slot);
  // An independent prepared root and an inline sequence vacancy both
  // own their backing regions. Only a vacancy needs a growth cursor.
  const auto& root=s->independent;
  const bool independent=root.slot && slot.slot==root.slot &&
      slot.start==root.start && slot.end==root.end && slot.top==root.top;
  auto& lease=s->leases[slot.slot];
  if (!independent && (!lease.growing || slot.start!=lease.limit-lease.unused ||
      slot.end>lease.limit || (!lease.children.empty() && lease.children.back().first>slot.start)))
    fail("invalid item region owner");
  lease.children.emplace_back(slot.start,child);
  return child;
} catch (...) {corbo::fail("native runtime exception");}

static void publish_prefix(CorboStack* s, CorboAddress holder, uint64_t link,
    CorboPositionBinding position, CorboBinding next) {
  s=storage(s,holder);
  {
    std::lock_guard<std::mutex> guard(s->lock);auto at=check(s,holder,link,8,8);
    auto current=s->bindings.find({holder.slot,at,0});auto growth=s->growth_limits.find({holder.slot,at});
    if(current==s->bindings.end() || current->second.is_constant || growth==s->growth_limits.end() ||
        !same(CorboBinding{current->second.stack,current->second.address},position.current) ||
        !same(growth->second,position.growth_limit))fail("position changed before commit");
    current->second=CorboOperand{next.stack,next.address,0,0,0};
  }
  {
    auto* data = next.stack;
    std::lock_guard<std::mutex> guard(data->lock);
    auto& lease = data->leases.at(next.address.slot);
    const auto old_end = position.current.address.end;
    const auto new_end = next.address.end;
    if (new_end > old_end) {
      auto bytes = new_end - old_end;
      if (lease.unused < bytes) fail("invalid growth accounting");
      lease.unused -= bytes;
      occupied_bytes.fetch_add(bytes, std::memory_order_relaxed);
    } else {
      auto bytes = old_end - new_end;
      while (!lease.children.empty() && lease.children.back().first >= new_end) {
        release_locked(data,lease.children.back().second);
        lease.children.pop_back();
      }
      auto retired = position.current.address;
      retired.start = new_end;
      clear_span(data, retired, false);
      lease.unused = add(lease.unused, bytes);
      occupied_bytes.fetch_sub(bytes, std::memory_order_relaxed);
    }
  }
}

extern "C" CorboPositionBinding corbo_position_shrink(CorboStack* s,
    CorboAddress holder, uint64_t link, uint64_t bytes) noexcept try {
  auto position = corbo_position_binding(s,holder,link);
  if (absent(position.growth_limit)) fail("position has no growth authority");
  auto value = position.current;
  auto current = corbo_address_info(value.stack,value.address);
  if (!bytes || bytes > current.size) fail("invalid position shrink");
  auto next = CorboBinding{value.stack,corbo_address_derive(value.stack,
      value.address,0,current.size-bytes,current.alignment)};
  publish_prefix(s,holder,link,position,next);
  return {next,position.growth_limit};
} catch (...) {corbo::fail("native runtime exception");}

extern "C" CorboPositionBinding corbo_position_commit(CorboStack* s,
    CorboAddress holder,uint64_t link,CorboBinding prepared) noexcept try {
  auto position=corbo_position_binding(s,holder,link);
  if(absent(position.growth_limit))fail("position has no growth authority");
  prepared=corbo_address_binding(prepared.stack,prepared.address);
  auto c=corbo_address_info(position.current.stack,position.current.address);
  auto n=corbo_address_info(prepared.stack,prepared.address);
  auto g=corbo_address_info(position.growth_limit.stack,position.growth_limit.address);
  if(prepared.stack!=position.current.stack || prepared.address.slot!=position.current.address.slot ||
      n.offset!=add(c.offset,c.size) || !n.size || add(c.size,n.size)>g.size)
    fail("invalid prepared position extension");
  auto next=CorboBinding{position.growth_limit.stack,corbo_address_derive(position.growth_limit.stack,
      position.growth_limit.address,0,add(c.size,n.size),c.alignment)};
  publish_prefix(s,holder,link,position,next);
  return {next,position.growth_limit};
} catch (...) {corbo::fail("native runtime exception");}
