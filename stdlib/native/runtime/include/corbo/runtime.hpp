// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once

#include <corbo/runtime.h>
#include <type_traits>
#include <utility>
#include <cstring>

namespace corbo {

// The public C++ descriptor preserves the two-word ABI. A caller can
// transport a const identity, never increment or redirect either field.
template<class T> class StaticAddress final {
    explicit StaticAddress(CorboStaticAddress key) noexcept
        : slot(key.slot), generation(key.generation) {}
    const uint64_t slot, generation;
    template<class U> friend CorboBinding resolve(const StaticAddress<U>&) noexcept;
    template<class U> friend bool free(const StaticAddress<U>&) noexcept;
public:
    static StaticAddress load(const void* descriptor) noexcept {
        uint64_t words[2];
        std::memcpy(words, descriptor, sizeof words);
        return StaticAddress({words[0], words[1]});
    }
};
static_assert(sizeof(StaticAddress<void>) == sizeof(CorboStaticAddress));

// Callers sharing a descriptor must serialize the complete access with free.
template<class T> inline CorboBinding resolve(const StaticAddress<T>& address) noexcept {
    return corbo_static_resolve({address.slot, address.generation});
}
template<class T> inline bool free(const StaticAddress<T>& address) noexcept {
    return corbo_static_free({address.slot, address.generation}) != 0;
}

// Supplied by the executing invocation. A synchronous call can have no
// executor. The workspace need not be the home of any incoming operand.
struct Context {
    const CorboRuntimeConfig* config;
    CorboStack* workspace;
    CorboRuntime* execution;
    uint64_t region_size = 0;
};

// One whole local reservation. A typed owner must finalize its contents
// before its storage member is destroyed. Attached views never own a root.
class Reservation final {
    CorboBinding root_;

public:
    Reservation(CorboStack* stack, uint64_t bytes, uint64_t alignment,
                uint64_t tail) noexcept
        : root_{stack, corbo_stack_reserve(stack, bytes, alignment, tail)} {}
    Reservation(const Reservation&) = delete;
    Reservation& operator=(const Reservation&) = delete;

    ~Reservation() noexcept {
        corbo_stack_release(root_.stack, root_.address);
    }

    CorboBinding binding() const noexcept { return root_; }
};

// The finalizer belongs to this C++ local, never to an address registry.
// Its destructor body runs before storage_ releases the whole reservation.
template<class Finalize>
class Local final {
    Reservation storage_;
    Finalize finalize_;

public:
    template<class Initialize>
    Local(CorboStack* stack, uint64_t bytes, uint64_t alignment, uint64_t tail,
          Initialize&& initialize, Finalize finalize) noexcept
        : storage_(stack, bytes, alignment, tail), finalize_(std::move(finalize)) {
        static_assert(std::is_nothrow_invocable_v<Initialize&&, CorboBinding>);
        static_assert(std::is_nothrow_invocable_v<Finalize&, CorboBinding>);
        std::forward<Initialize>(initialize)(storage_.binding());
    }
    Local(const Local&) = delete;
    Local& operator=(const Local&) = delete;

    ~Local() noexcept { finalize_(storage_.binding()); }

    CorboBinding binding() const noexcept { return storage_.binding(); }
};

// Standalone scalars and scalar vector elements share a single ABI codec.
namespace detail {
template<class T>
inline constexpr bool scalar_v =
    std::is_same_v<T, int8_t> || std::is_same_v<T, uint8_t> ||
    std::is_same_v<T, int16_t> || std::is_same_v<T, uint16_t> ||
    std::is_same_v<T, int32_t> || std::is_same_v<T, uint32_t> ||
    std::is_same_v<T, int64_t> || std::is_same_v<T, uint64_t> ||
    std::is_same_v<T, float> || std::is_same_v<T, double> || std::is_same_v<T, bool>;

template<class T> struct ScalarLayout {
    static_assert(scalar_v<T>);
    static constexpr uint64_t stride = sizeof(T), alignment = stride;
    static_assert(alignof(T) == alignment && sizeof(bool) == 1 &&
                  sizeof(float) == 4 && sizeof(double) == 8);

    // Bytes initialized by Corbo need not contain a live C++ T object.
    struct Element {
        CorboBinding slot;

        T load() const noexcept {
            T value;
            std::memcpy(&value, corbo_address_read(slot.stack, slot.address, 0, stride, alignment), stride);
            return value;
        }

        void store(T value) const noexcept {
            std::memcpy(corbo_address_access(slot.stack, slot.address, 0, stride, alignment), &value, stride);
        }
    };

    static Element map(CorboBinding slot) noexcept { return {slot}; }
    static void construct(CorboBinding slot, T value) noexcept { map(slot).store(value); }
    static void destroy(CorboBinding) noexcept {}
};

} // namespace detail

// Scoped native result. Preserve the selected stack and bounds, never a
// pointer to the callee's descriptor. There is no release or ownership hook.
template<class T> class Address final {
    const CorboBinding value_;
public:
    explicit Address(CorboBinding value) noexcept : value_(value) {}

    template<class U = T, std::enable_if_t<detail::scalar_v<U> &&
                                           std::is_same_v<U, T>, int> = 0>
    T load() const noexcept {
        return detail::ScalarLayout<T>::map(value_).load();
    }

    const void* data() const noexcept {
        const auto info = corbo_address_info(value_.stack, value_.address);
        return corbo_address_read(value_.stack, value_.address, 0, info.size, info.alignment);
    }
};

template<class T> class Scalar final {
    using Layout = detail::ScalarLayout<T>;
    Reservation storage_;
public:
    Scalar(CorboStack* stack, T initial) noexcept
        : storage_(stack, Layout::stride, Layout::alignment, 0) {
        Layout::construct(binding(), initial);
    }
    CorboBinding binding() const noexcept { return storage_.binding(); }
    T load() const noexcept { return Layout::map(binding()).load(); }
    void store(T value) noexcept { Layout::map(binding()).store(value); }
};

class NativeScope;

class Attachment final {
    friend class NativeScope;

    CorboMark mark() const noexcept {
        return corbo_stack_mark(context.workspace);
    }
    void release_scope(CorboMark entry) const noexcept {
        corbo_stack_leave(context.workspace, entry);
    }

public:
    const Context context;

    [[nodiscard]] Reservation reserve(uint64_t bytes, uint64_t alignment,
                                      uint64_t tail = 0) const noexcept {
        return Reservation(context.workspace, bytes, alignment, tail);
    }

    void set_reclaim_threshold(uint64_t bytes) const noexcept {
        corbo_stack_set_reclaim_threshold(context.workspace, bytes);
    }

    // Use the concrete ABI layout supplied by the binding. Initialization
    // must finish in place. A published container item has its own owner.
    template<class Initialize, class Finalize>
    [[nodiscard]] auto create(uint64_t bytes, uint64_t alignment, uint64_t tail,
                              Initialize&& initialize, Finalize&& finalize) const noexcept {
        return Local<std::decay_t<Finalize>>(context.workspace, bytes, alignment, tail,
                                             std::forward<Initialize>(initialize),
                                             std::forward<Finalize>(finalize));
    }

    // C++17 constructs the typed owner directly in its final location.
    template<class T, class... Args>
    [[nodiscard]] auto create(Args&&... args) const noexcept {
        if constexpr (detail::scalar_v<T>)
            return Scalar<T>(context.workspace, std::forward<Args>(args)...);
        else
            return T(*this, std::forward<Args>(args)...);
    }
};

// The generated call boundary holds this guard outside the native body.
// Its destructor runs after every block-local C++ destructor.
class NativeScope final {
    Attachment runtime_;
    CorboMark entry_;

public:
    explicit NativeScope(Attachment runtime) noexcept
        : runtime_(runtime), entry_(runtime.mark()) {}
    NativeScope(const NativeScope&) = delete;
    NativeScope& operator=(const NativeScope&) = delete;

    ~NativeScope() noexcept { runtime_.release_scope(entry_); }
};

class Runtime final {
    CorboRuntimeConfig config_;
    CorboStack* stack_;
    CorboRuntime* execution_ = nullptr;

public:
    explicit Runtime(uint64_t capacity = 0, uint32_t workers = 0) noexcept
        : config_{CORBO_RUNTIME_ABI_VERSION, workers, capacity},
          stack_(corbo_stack_open(capacity)) {}
    Runtime(const Runtime&) = delete;
    Runtime& operator=(const Runtime&) = delete;

    ~Runtime() noexcept {
        if (execution_) corbo_runtime_close(execution_);
        corbo_stack_close(stack_);
    }

    static Attachment attach(Context context) noexcept { return {context}; }

    // Unchecked bridge. The caller supplies the address of a live Context
    // with the same ABI. A value pointer or stack pointer is not a Context.
    static Attachment attach(const void* address) noexcept {
        return attach(*static_cast<const Context*>(address));
    }

    Attachment current() const noexcept {
        return attach({&config_, stack_, execution_});
    }
    CorboStack* stack() const noexcept { return stack_; }

    void set_reclaim_threshold(uint64_t bytes) const noexcept {
        current().set_reclaim_threshold(bytes);
    }

    template<class Initialize, class Finalize>
    [[nodiscard]] auto create(uint64_t bytes, uint64_t alignment, uint64_t tail,
                              Initialize&& initialize, Finalize&& finalize) const noexcept {
        return current().create(bytes, alignment, tail, std::forward<Initialize>(initialize),
                                std::forward<Finalize>(finalize));
    }

    CorboRuntime* execution() noexcept {
        if (!execution_) execution_ = corbo_runtime_open(config_);
        return execution_;
    }

    template<class T, class... Args>
    [[nodiscard]] auto create(Args&&... args) const noexcept {
        return current().create<T>(std::forward<Args>(args)...);
    }
};
} // namespace corbo
