// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once
#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <new>
#include "corbo/runtime.h"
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

// Placement is provided by the Corbo state and waiter, never by the heap.
using BlockingLock = std::mutex;
struct AsyncLock {
    struct Waiter {
        enum Phase { Fresh, Queued, Granted, Consumed } phase = Fresh;
        CorboWaker wake{};
        Waiter* prev = nullptr;
        Waiter* next = nullptr;
    };

    std::mutex lock;
    bool acquired = false;
    Waiter* first = nullptr;
    Waiter* last = nullptr;

    CorboPoll poll(Waiter& w, CorboWaker wake) {
        std::lock_guard<std::mutex> guard(lock);
        if (w.phase == Waiter::Consumed) std::abort();
        if (w.phase == Waiter::Queued) {
            w.wake = wake;
            return CORBO_PENDING;
        }
        if (w.phase == Waiter::Fresh && acquired) {
            w.phase = Waiter::Queued;
            w.wake = wake;
            w.prev = last;
            if (last) last->next = &w;
            else first = &w;
            last = &w;
            return CORBO_PENDING;
        }
        // Free on entry, or granted exclusively to this waiter.
        acquired = true;
        w.phase = Waiter::Consumed;
        return CORBO_READY;
    }

    void unlink_locked(Waiter& w) {
        if (w.prev) w.prev->next = w.next;
        else first = w.next;
        if (w.next) w.next->prev = w.prev;
        else last = w.prev;
        w.prev = w.next = nullptr;
    }

    CorboWaker handoff_locked() {
        if (!first) {
            acquired = false;
            return {};
        }
        Waiter& w = *first;
        unlink_locked(w);
        w.phase = Waiter::Granted;
        return w.wake;
    }

    void leave() {
        CorboWaker next{};
        {
            std::lock_guard<std::mutex> guard(lock);
            next = handoff_locked();
        }
        if (next.runtime) corbo_wake(next);
    }

    void cancel(Waiter& w) {
        CorboWaker next{};
        {
            std::lock_guard<std::mutex> guard(lock);
            if (w.phase == Waiter::Queued) unlink_locked(w);
            if (w.phase == Waiter::Granted) next = handoff_locked();
            w.phase = Waiter::Consumed;
        }
        if (next.runtime) corbo_wake(next);
    }
};

template<class T> void construct(void* storage) noexcept {
    static_assert(sizeof(T) <= sizeof(uint64_t)*16 && alignof(T) <= alignof(uint64_t));
    ::new(storage) T{};
}
template<class T> void destroy(void* storage) noexcept {
    static_cast<T*>(storage)->~T();
}
}
