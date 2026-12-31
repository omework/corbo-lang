// SPDX-License-Identifier: MIT OR Apache-2.0
#include "internal.hpp"
#include <corbo/boot.hpp>

namespace corbo {
const ProcessRuntime runtime{};
namespace {
enum class Phase { cold, running, draining, stopped };
struct Process {
    std::mutex lock;
    std::atomic<Phase> phase{Phase::cold};
    CorboRuntimeConfig config{};
    uint64_t region = 0;
    std::atomic<CorboRuntime*> executor{nullptr};
    unsigned foreign = 0;
};
Process process;

// The activation changes on each nested native entry and each task poll.
// A caller with a supplied workspace never needs a thread-owned stack.
thread_local bool startup_owner = false;
thread_local CorboStack* selected = nullptr;
thread_local uint64_t region = 0;
struct ThreadStack {
    CorboStack* stack = nullptr;
    ~ThreadStack() {
        if (!stack) return;
        corbo_stack_close(stack);
        std::lock_guard<std::mutex> guard(process.lock);
        if (!startup_owner) --process.foreign;
    }
};
thread_local ThreadStack local;

CorboStack* thread_stack() noexcept {
    if (!local.stack) {
        std::lock_guard<std::mutex> guard(process.lock);
        if (process.phase != Phase::running) fail("runtime is not running");
        local.stack = corbo_stack_open(process.config.datastack_capacity);
        ++process.foreign;
    }
    return local.stack;
}

void require_active() noexcept {
    const auto phase = process.phase.load();
    if (phase != Phase::running && !(phase == Phase::draining && selected))
        fail("runtime is not running");
}
} // namespace

void ProcessRuntime::boot(CorboRuntimeConfig config, uint64_t bytes) const noexcept {
    std::lock_guard<std::mutex> guard(process.lock);
    if (process.phase != Phase::cold) fail("runtime can only boot once");
    if (config.abi_version != CORBO_RUNTIME_ABI_VERSION) fail("runtime ABI version mismatch");
    startup_owner = true;
    process.config = config;
    process.region = bytes;
    local.stack = corbo_stack_open(config.datastack_capacity);
    process.phase = Phase::running;
}

Attachment ProcessRuntime::current() const noexcept {
    require_active();
    return Runtime::attach({&process.config, selected ? selected : thread_stack(),
                            process.executor.load(), selected ? region : process.region});
}

CorboRuntime* ProcessRuntime::execution() const noexcept {
    require_active();
    if (!selected) (void)thread_stack();
    if (auto* running = process.executor.load()) return running;
    std::lock_guard<std::mutex> guard(process.lock);
    if (process.phase != Phase::running) fail("runtime is not running");
    if (!process.executor) process.executor = corbo_runtime_open(process.config);
    return process.executor.load();
}

void ProcessRuntime::shutdown() const noexcept {
    {
        std::lock_guard<std::mutex> guard(process.lock);
        if (process.phase != Phase::running) fail("runtime is not running");
        if (!startup_owner || selected)
            fail("only the startup owner can shut down the runtime outside a call");
        if (process.foreign) fail("join foreign threads before runtime shutdown");
        process.phase = Phase::draining;
    }
    // Never hold the startup lock across callbacks or joins. The executor
    // remains discoverable while a final poll or destructor is running.
    corbo_runtime_close(process.executor.load());
    process.executor = nullptr;
    corbo_stack_close(local.stack);
    local.stack = nullptr;
    process.phase = Phase::stopped;
}

detail::Workspace::Workspace(CorboStack* stack, uint64_t bytes) noexcept
    : previous_(selected), previous_region_(region) {
    if (!stack) fail("missing execution workspace");
    selected = stack;
    region = bytes;
}

detail::Workspace::Workspace(const CorboContext& task) noexcept
    : previous_(selected), previous_region_(region) {
    if (task.task.runtime == process.executor.load()) {
        // An unstarted future can be destroyed before its first poll.
        selected = task.stack ? task.stack : task.frame_stack;
        region = process.region;
    }
}

detail::Workspace::~Workspace() noexcept {
    selected = previous_;
    region = previous_region_;
}
} // namespace corbo
