// SPDX-License-Identifier: MIT OR Apache-2.0
#include <corbo/boot.hpp>

extern "C" bool check_peer(const corbo::ProcessRuntime*, corbo::Context,
                           CorboStaticAddress, CorboBinding) noexcept;

int main() {
    corbo::runtime.boot({CORBO_RUNTIME_ABI_VERSION, 1, 1 << 20}, 1024);
    corbo::runtime.execution();
    const auto context = corbo::runtime.current().context;
    CorboAddress root{};
    auto* storage = corbo_static_reserve(context.workspace, 8, 8, 0, &root);
    CorboBinding target{storage, root};
    const auto id = corbo_static_publish(target, [](CorboBinding, uint64_t) noexcept {}, 0);
    const bool shared = check_peer(&corbo::runtime, context, id, target);
    const bool released = corbo_static_free(id);
    corbo::runtime.shutdown();
    return shared && released ? 0 : 1;
}
