// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once
#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <vector>

// The only shared items are explicit native synchronization resources.
// An endpoint owns one reference. Waiting operations keep their endpoint alive.
namespace corbo_sync {
struct Resource {
    std::atomic<size_t> owners{1};
    std::mutex lock;
    std::condition_variable changed;
    virtual ~Resource() = default;
    void retain() {
        if (owners.fetch_add(1, std::memory_order_relaxed) == SIZE_MAX)
            std::abort();
    }
    void release() {
        if (owners.fetch_sub(1, std::memory_order_acq_rel) == 1) delete this;
    }
};

struct Channel final : Resource {
    explicit Channel(size_t capacity) : cells(capacity) {
        if (!capacity) std::abort();
    }
    std::vector<uint64_t> cells;
    size_t head = 0, used = 0;
    bool closed = false;

    bool send(uint64_t value) {
        std::unique_lock<std::mutex> guard(lock);
        changed.wait(guard,[this]{ return closed || used < cells.size(); });
        if (closed) return false;
        cells[(head + used) % cells.size()] = value;
        ++used;
        changed.notify_all();
        return true;
    }
    bool receive(uint64_t &value) {
        std::unique_lock<std::mutex> guard(lock);
        changed.wait(guard,[this]{ return closed || used; });
        if (!used) return false;
        value = cells[head];
        head = (head + 1) % cells.size();
        --used;
        changed.notify_all();
        return true;
    }
    void close() {
        std::lock_guard<std::mutex> guard(lock);
        closed = true;
        changed.notify_all();
    }
};

// The logical guard may cross a suspension. Never keep a native mutex
// locked between polls, since another worker may resume the task.
struct Gate final : Resource {
    uint64_t value;
    bool taken = false;
    explicit Gate(uint64_t initial) : value(initial) {}
    void acquire() {
        std::unique_lock<std::mutex> guard(lock);
        changed.wait(guard,[this]{ return !taken; });
        taken = true;
        retain();
    }
    void leave() {
        {
            std::lock_guard<std::mutex> guard(lock);
            taken = false;
            changed.notify_one();
        }
        release();
    }
};
}
