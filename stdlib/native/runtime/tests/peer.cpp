// SPDX-License-Identifier: MIT OR Apache-2.0
#include <corbo/boot.hpp>

extern "C" bool check_peer(const corbo::ProcessRuntime* host, corbo::Context expected,
                           CorboStaticAddress key, CorboBinding target) noexcept {
    const auto here = corbo::runtime.current().context;
    const auto resolved = corbo_static_resolve(key);
    auto value = corbo::runtime.create<int64_t>(42);
    return host == &corbo::runtime && here.config == expected.config &&
           here.workspace == expected.workspace && here.region_size == expected.region_size &&
           expected.execution == corbo::runtime.execution() &&
           value.binding().stack == expected.workspace && value.load() == 42 &&
           resolved.stack == target.stack && resolved.address.slot == target.address.slot;
}
