// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once
#include <corbo/runtime.hpp>

namespace corbo {

// One compiled definition shared by host code and generated entry points.
// Context selection never changes the home of an incoming binding.
class ProcessRuntime final {
public:
    void boot(CorboRuntimeConfig config = {CORBO_RUNTIME_ABI_VERSION, 0, 0},
              uint64_t region_size = 0) const noexcept;
    void shutdown() const noexcept;
    Attachment current() const noexcept;
    CorboStack* stack() const noexcept { return current().context.workspace; }
    CorboRuntime* execution() const noexcept;

    // Independent scalar storage follows exactly the same publication and
    // release path as a Corbo !auto constructor. create() stays scope-local.
    template<class T, std::enable_if_t<detail::scalar_v<T>, int> = 0>
    [[nodiscard]] StaticAddress<T> allocate(T value) const noexcept {
        using Layout = detail::ScalarLayout<T>;
        const auto context = current().context;
        CorboAddress root{};
        auto* home = corbo_static_reserve(context.workspace, Layout::stride,
                                          Layout::alignment, 0, &root);
        const CorboBinding binding{home, root};
        Layout::construct(binding, value);
        const auto key = corbo_static_publish(binding, nullptr, context.region_size);
        return StaticAddress<T>::load(&key);
    }

    template<class T, class... Args>
    [[nodiscard]] auto create(Args&&... args) const noexcept {
        return current().create<T>(std::forward<Args>(args)...);
    }
};
#if defined(_WIN32) && defined(CORBO_RUNTIME_DLL_IMPORT)
__declspec(dllimport)
#endif
extern const ProcessRuntime runtime;

namespace detail {
// An activation borrows a workspace. The planner or task owns its storage.
// Unwinding restores the outer selection before that storage is released.
class Workspace final {
    CorboStack* previous_;
    uint64_t previous_region_;

public:
    Workspace(CorboStack* stack, uint64_t region_size) noexcept;
    explicit Workspace(const CorboContext& task) noexcept;
    ~Workspace() noexcept;
    Workspace(const Workspace&) = delete;
    Workspace& operator=(const Workspace&) = delete;
};
} // namespace detail
} // namespace corbo
