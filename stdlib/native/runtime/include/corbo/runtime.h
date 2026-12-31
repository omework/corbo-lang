#ifndef CORBO_RUNTIME_H
#define CORBO_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
#define CORBO_NOEXCEPT noexcept
extern "C" {
#else
#define CORBO_NOEXCEPT
#endif
#if defined(__GNUC__) || defined(__clang__)
#define CORBO_RETURNS_NONNULL __attribute__((returns_nonnull))
#else
#define CORBO_RETURNS_NONNULL
#endif
#define CORBO_RUNTIME_ABI_VERSION 5u

typedef struct CorboStack CorboStack;
typedef struct CorboRuntime CorboRuntime;
/* Native transport only. start/end are stack-relative, end exclusive.
 * slot distinguishes incarnations without indexing a reservation table.
 * rewind includes alignment padding. Only a root has a nonzero charged top.
 * A checked caller supplies live addresses. Unchecked code must never forge
 * bounds or reuse an address after the underlying storage has been released. */
typedef struct {
  uint64_t stack, slot, start, end, alignment, rewind, top;
} CorboAddress;
/* Save the enclosing boundary in the caller, including for nested empty scopes. */
typedef struct {
  uint64_t stack, id, parent_id, parent_floor;
} CorboMark;
typedef struct {
  uint64_t offset, size, alignment;
} CorboAddressInfo;
typedef struct {
  uint64_t capacity, cursor, page_size, committed_bytes, live_slots;
} CorboStackInfo;
typedef struct {
  uint64_t reserved, committed, occupied;
} CorboMemoryStats;
CorboMemoryStats corbo_memory_stats(void) CORBO_NOEXCEPT;
uint32_t corbo_runtime_abi_version(void) CORBO_NOEXCEPT;
/* Zero selects available memory per online CPU; no payload is committed here.
 */
CorboStack *corbo_stack_open(uint64_t capacity) CORBO_NOEXCEPT;
/* A planned independent reservation has a dedicated virtual segment.
 * Only generated release and execution cleanup can retire this segment. */
CorboStack *corbo_static_reserve(CorboStack *, uint64_t size, uint64_t alignment,
                                 uint64_t tail, CorboAddress *root) CORBO_NOEXCEPT;
void corbo_stack_close(CorboStack *) CORBO_NOEXCEPT;
CorboAddress corbo_stack_reserve(CorboStack *, uint64_t size,
                                 uint64_t alignment,
                                 uint64_t forbidden_tail) CORBO_NOEXCEPT;
CorboAddress corbo_address_derive(CorboStack *, CorboAddress, uint64_t offset,
                                  uint64_t size,
                                  uint64_t alignment) CORBO_NOEXCEPT;
/* Immutable executable data. Registration/derivation uses the same bounded
 * address contract; static spans have program lifetime and no datastack charge. */
CorboAddress corbo_address_static(const void *, uint64_t size,
                                   uint64_t alignment) CORBO_NOEXCEPT;
const void *corbo_address_read(CorboStack *, CorboAddress, uint64_t offset,
                                uint64_t size, uint64_t alignment) CORBO_NOEXCEPT;
/* Hidden cross-workspace component binding. The source stack must outlive
 * its validated use; this metadata neither transfers nor validates ownership. */
typedef struct { CorboStack *stack; CorboAddress address; } CorboBinding;
/* Independent storage uses a typed descriptor in Corbo. Only this two-word
 * identity crosses the native boundary. Resolution grants no lifetime pin. */
typedef struct { const uint64_t slot, generation; } CorboStaticAddress;
typedef void (*CorboStaticCleanup)(CorboBinding, uint64_t) CORBO_NOEXCEPT;
CorboStaticAddress corbo_static_publish(CorboBinding, CorboStaticCleanup,
                                        uint64_t region_size) CORBO_NOEXCEPT;
CorboBinding corbo_static_resolve(CorboStaticAddress) CORBO_NOEXCEPT;
int corbo_static_free(CorboStaticAddress) CORBO_NOEXCEPT;
/* Compiler-managed position metadata, not language payload layout. current is
 * initialized storage; a zero growth_limit denotes no growth authority. */
typedef struct {
  CorboBinding current, growth_limit;
} CorboPositionBinding;
/* Trusted initialization/replacement of a previously validated position. A
 * growth limit is explicit original-owner authority; never infer it from current.
 * Both bindings must designate a prefix of the same live usable reservation. */
void corbo_position_binding_set(CorboStack *, CorboAddress holder, uint64_t link,
                                 CorboPositionBinding) CORBO_NOEXCEPT;
CorboPositionBinding corbo_position_binding(CorboStack *, CorboAddress holder,
                                            uint64_t link) CORBO_NOEXCEPT;
/* Check/derive the next span without writing data, changing initialized bounds,
 * committing pages, or advancing the datastack cursor. */
CorboBinding corbo_position_prepare(CorboStack *, CorboAddress holder,
                                     uint64_t link, uint64_t size,
                                     uint64_t alignment) CORBO_NOEXCEPT;
/* Publish only after caller-proved successful construction in the prepared span.
 * Reject nonadjacent, stale, foreign or over-capacity spans. This operation does
 * not construct/finalize values or publish a language descriptor's item count. */
CorboPositionBinding corbo_position_commit(CorboStack *, CorboAddress holder,
                                           uint64_t link,
                                           CorboBinding prepared) CORBO_NOEXCEPT;
/* Allocate backing on the prepared slot's home stack. It is reclaimed
 * with the slot after item finalization. */
CorboAddress corbo_reserve_item_region(CorboStack *, CorboAddress slot,
    uint64_t size, uint64_t alignment, uint64_t tail) CORBO_NOEXCEPT;
/* Shorten a finalized suffix without releasing or changing the backing slot. */
CorboPositionBinding corbo_position_shrink(CorboStack *, CorboAddress holder,
                                           uint64_t link, uint64_t bytes) CORBO_NOEXCEPT;
/* Native transport for an already validated operand, used by component cells
 * and task results. Constants have no ownership address or payload reservation. */
typedef struct {
  CorboStack *stack;
  CorboAddress address;
  /* Existing immutable constant operands have no ownership address. Their
     already evaluated bits travel as native metadata; the typed caller knows
     their type. This is not storage for a constructed owned runtime value. */
  uint64_t constant;
  uint32_t is_constant;
  /* Retained for binary layout compatibility. Ignored on input. */
  uint32_t reserved;
} CorboOperand;
/* A taken result transfers a bounded binding, never a payload copy. A unit
   result is {NULL,{0}}. The generated plan retains/reclaims its reservations;
   this record confers no ownership, cleanup or release policy of its own. */
typedef CorboOperand CorboTaskResult;
/* Static layout supplied by generated code. Zero identifies an explicit
 * address word. Inline components use the concrete target type key so a
 * first field and its containing value can share an offset. */
typedef struct { uint64_t key, offset, size, align; } CorboCell;
void corbo_cell_set(CorboStack *,CorboAddress,CorboCell,CorboOperand) CORBO_NOEXCEPT;
CorboOperand corbo_cell_get(CorboStack *,CorboAddress,CorboCell) CORBO_NOEXCEPT;
void corbo_component_operand_set(CorboStack *,CorboAddress,uint64_t link,CorboOperand) CORBO_NOEXCEPT;
CorboOperand corbo_component_operand(CorboStack *,CorboAddress,uint64_t link,uint64_t size,uint64_t alignment) CORBO_NOEXCEPT;
/* Resolve the actual storage context, including program-lifetime static spans.
   Validation/normalization commits no pages and grants no ownership. */
CorboBinding corbo_address_binding(CorboStack *,CorboAddress) CORBO_NOEXCEPT;
void corbo_component_binding_set(CorboStack *,CorboAddress,uint64_t link,CorboBinding) CORBO_NOEXCEPT;
CorboBinding corbo_component_binding(CorboStack *,CorboAddress,uint64_t link,uint64_t size,uint64_t alignment) CORBO_NOEXCEPT;
void corbo_component_clear(CorboStack *,CorboAddress,uint64_t link) CORBO_NOEXCEPT;
/* Transport compiler-proved component finalization disposition, without
 * performing ownership validation or touching payload pages. */
CorboAddressInfo corbo_address_info(CorboStack *, CorboAddress) CORBO_NOEXCEPT;
void corbo_address_check(CorboStack *, CorboAddress, uint64_t offset,
                         uint64_t size, uint64_t alignment) CORBO_NOEXCEPT;
/* Validate the full span, then make only its intersecting pages accessible. */
CORBO_RETURNS_NONNULL void *
corbo_address_access(CorboStack *, CorboAddress, uint64_t offset, uint64_t size,
                     uint64_t alignment) CORBO_NOEXCEPT;
/* Resolve a live bounded virtual span without reading/committing payload.
 * The result is non-null even before pages are backed. Dereference requires
 * corbo_address_access for the actual byte span first. */
CORBO_RETURNS_NONNULL void *
corbo_address_pointer(CorboStack *, CorboAddress, uint64_t offset,
                      uint64_t size, uint64_t alignment) CORBO_NOEXCEPT;
/* Address-sized component links keep capability metadata outside value bytes.
 * Export/import do not touch payload pages. Imports retain the exported bounds.
 */
uint64_t corbo_address_export(CorboStack *, CorboAddress) CORBO_NOEXCEPT;
CorboAddress corbo_address_import(CorboStack *, uint64_t word, uint64_t size,
                                  uint64_t alignment) CORBO_NOEXCEPT;
void corbo_address_pin(CorboStack *, CorboAddress) CORBO_NOEXCEPT;
void corbo_address_unpin(CorboStack *, CorboAddress) CORBO_NOEXCEPT;
/* Caller has finalized the value before release; no destructor runs implicitly.
 */
void corbo_stack_release(CorboStack *, CorboAddress) CORBO_NOEXCEPT;
CorboMark corbo_stack_mark(CorboStack *) CORBO_NOEXCEPT;
/* Strict reset requires an empty interval. Leaving a native scope also
 * permits surviving reservations, without ever rewinding across them. */
void corbo_stack_reset(CorboStack *, CorboMark) CORBO_NOEXCEPT;
void corbo_stack_leave(CorboStack *, CorboMark) CORBO_NOEXCEPT;
/* Per workspace. Zero (default) immediately decommits whole dead suffix
 * pages. A positive threshold batches eligible committed bytes. Changing
 * policy also applies it to pages already eligible on this stack. */
void corbo_stack_set_reclaim_threshold(CorboStack *, uint64_t bytes) CORBO_NOEXCEPT;
/* Flush even when below the threshold. Returns bytes actually decommitted. */
uint64_t corbo_stack_reclaim(CorboStack *) CORBO_NOEXCEPT;
CorboStackInfo corbo_stack_info(CorboStack *) CORBO_NOEXCEPT;

/* Startup configuration. Zero workers selects online CPU count; zero stack uses
   the memory default above. No source annotation or std pool is implied. */
typedef struct {
  uint32_t abi_version, worker_count;
  uint64_t datastack_capacity;
} CorboRuntimeConfig;
typedef struct {
  CorboRuntime *runtime;
  uint64_t id;
} CorboTask;
typedef CorboTask CorboWaker;
typedef struct {
  CorboTask task;
  CorboWaker waker;  /* polling root, preserved through direct child awaits */
  CorboStack *stack; /* task-owned, stable across polls/migration */
  CorboStack *frame_stack;
  CorboAddress frame;
} CorboContext;
typedef enum { CORBO_PENDING = 0, CORBO_YIELD = 1, CORBO_READY = 2 } CorboPoll;
typedef enum {
  CORBO_DROP_UNSTARTED = 0,
  CORBO_DROP_CONSUMED = 1,
  CORBO_DROP_ABANDONED = 2,
  CORBO_DROP_SUSPENDED = 3,
  CORBO_DROP_LAUNCH_FAILED = 4
} CorboDropReason;
/* Generated callbacks own typed initialization, restitution, result binding
   and finalization. Raw frame pointers confer no initialization/access
   permission; callbacks must access their actual byte spans through bounded
   addresses. */
typedef CorboPoll (*CorboPollFn)(void *, CorboContext *);
typedef void (*CorboTakeFn)(void *, CorboContext *, CorboTaskResult *);
typedef void (*CorboDropFn)(void *, CorboContext *, CorboDropReason);
typedef struct {
  CorboPollFn poll;
  CorboTakeFn take;
  CorboDropFn drop;
} CorboTaskCallbacks;
/* Definition is static. A queue owns one outstanding poll per descriptor.
   Consume it once, never after completion. Wakers use separate revocable IDs. */
typedef struct {
  const char *name;
  CorboTaskCallbacks callbacks;
} CorboFutureDefinition;
typedef struct { void *execution; } CorboFutureDescriptor;
typedef uint32_t (*CorboEnqueue)(void *queue, CorboFutureDescriptor);
void corbo_future_submit(CorboTask, void *queue, CorboEnqueue) CORBO_NOEXCEPT;
CorboPoll corbo_future_poll(CorboFutureDescriptor) CORBO_NOEXCEPT;
const char *corbo_future_name(CorboFutureDescriptor) CORBO_NOEXCEPT;
void corbo_babi_start(CorboRuntime *) CORBO_NOEXCEPT;
void corbo_babi_shutdown(CorboRuntime *) CORBO_NOEXCEPT;

typedef struct {
  uint32_t is_send; /* certified captured inputs and stored suspension state */
  uint32_t release_frame; /* consume whole reservation after typed cleanup; 0
                             for inline/std-owned storage */
} CorboTaskOptions;
CorboRuntime *corbo_runtime_open(CorboRuntimeConfig) CORBO_NOEXCEPT;
uint32_t corbo_runtime_pending(CorboRuntime *) CORBO_NOEXCEPT;
/* Drain abandoned launched work, stop/join workers. All owning handles must
   have been consumed/dropped. External wakers must not outlive this runtime. */
void corbo_runtime_close(CorboRuntime *) CORBO_NOEXCEPT;
/* Creation pins already initialized captures and never polls the body. */
CorboTask corbo_task_create(CorboRuntime *, CorboStack *, CorboAddress,
                            CorboTaskCallbacks,
                            CorboTaskOptions) CORBO_NOEXCEPT;
CorboTask corbo_future_create(CorboRuntime *, CorboStack *, CorboAddress,
                              const CorboFutureDefinition *,
                              CorboTaskOptions) CORBO_NOEXCEPT;
/* Retain a caller-supplied attachment through typed completion or drop. */
void corbo_future_attach(CorboTask, CorboStack *) CORBO_NOEXCEPT;
/* Launch/take/join return 1 on success, 0 on launch failure. A failed launch
   retains a consumable/droppable handle and leaves the result record empty. */
/* Dedicated OS thread. Take joins it. Abandoning independent work lets the thread finish. */
uint32_t corbo_thread_spawn(CorboTask) CORBO_NOEXCEPT;
/* Bound launch. Independent storage permits nonblocking abandonment. */
uint32_t corbo_task_spawn_bound(CorboTask, uint32_t blocking) CORBO_NOEXCEPT;
uint32_t corbo_task_spawn(CorboTask)
    CORBO_NOEXCEPT; /* requires compiler-certified send */
uint32_t corbo_task_spawn_blocking(CorboTask)
    CORBO_NOEXCEPT; /* dedicated worker; never occupies poll workers */
/* Drive a fresh local task or wait for a launched task, leaving take to
   the generated typed consumer. A failed launch still requires cleanup. */
uint32_t corbo_task_complete(CorboTask) CORBO_NOEXCEPT;
void corbo_task_block_on(CorboTask, CorboTaskResult *result)
    CORBO_NOEXCEPT; /* local; allows !send */
uint32_t corbo_task_join(CorboTask, CorboTaskResult *result) CORBO_NOEXCEPT;
/* The caller supplies only native binding metadata, not language value storage.
   On success its backing must remain valid after frame/workspace cleanup. */
/* Request dedicated dispatch of the immediately awaited send child.
   The request belongs to this task and is consumed at the first poll. */
void corbo_offload_next(CorboContext *) CORBO_NOEXCEPT;
/* Direct child execution stays on the parent's poll thread. */
CorboPoll corbo_task_poll_child(CorboTask child,
                                CorboContext *parent) CORBO_NOEXCEPT;
uint32_t corbo_task_take(CorboTask, CorboTaskResult *result) CORBO_NOEXCEPT;
void corbo_task_drop(CorboTask) CORBO_NOEXCEPT;
uint32_t corbo_task_wait(CorboTask, CorboContext *parent)
    CORBO_NOEXCEPT; /* completion registration; no blocking */
void corbo_wake(CorboWaker)
    CORBO_NOEXCEPT; /* coalesced, stale task IDs ignored while runtime lives */
/* Replacement scheduler: install once on the startup thread before first
   launch. Hooks are serialized, enqueue-only (never poll inline). Poll outside
   hooks. stop requests exit; the runtime joins workers registered below.
   Runtime retains common task identity, poll exclusion, completion,
   finalization and storage leases. */
typedef struct {
  uint32_t (*spawn)(void *, CorboTask);
  uint32_t (*spawn_blocking)(void *, CorboTask);
  void (*wake)(void *, CorboTask);
  void (*stop)(void *);
} CorboScheduler;
void corbo_runtime_set_scheduler(CorboRuntime *, CorboScheduler,
                                 void *state) CORBO_NOEXCEPT;
typedef void (*CorboWorkerFn)(void *);
uint32_t corbo_runtime_start_worker(CorboRuntime *, CorboWorkerFn,
                                    void *state) CORBO_NOEXCEPT;
CorboPoll corbo_task_poll(CorboTask)
    CORBO_NOEXCEPT; /* replacement scheduler drive primitive */
#ifdef __cplusplus
}
#endif
#undef CORBO_RETURNS_NONNULL
#undef CORBO_NOEXCEPT
#endif
