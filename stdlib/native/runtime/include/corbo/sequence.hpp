// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once
#include <corbo/runtime.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace corbo::detail {

static_assert(CORBO_RUNTIME_ABI_VERSION == 5, "incompatible sequence ABI");

[[noreturn]] inline void sequence_failure(const char* reason) noexcept {
    std::fprintf(stderr, "corbo backend: %s\n", reason);
    std::abort();
}

// The only stored state is the live descriptor binding. Its initialized
// prefix and growth limit can belong to a different stack.
class Sequence {
    CorboBinding field_;

    void write_word(uint64_t offset, uint64_t value) const noexcept {
        std::memcpy(corbo_address_access(field_.stack, field_.address, offset, 8, 8),
                    &value, 8);
    }

public:
    static constexpr uint64_t size = 16, alignment = 8;
    explicit Sequence(CorboBinding field) noexcept : field_(field) {}

    CorboBinding binding() const noexcept { return field_; }

    void initialize(CorboBinding region) const noexcept {
        auto align = corbo_address_info(region.stack, region.address).alignment;
        auto empty = corbo_address_derive(region.stack, region.address, 0, 0, align);
        write_word(0, corbo_address_export(region.stack, empty));
        write_word(8, 0);
        corbo_position_binding_set(field_.stack, field_.address, 0,
                                   {{region.stack, empty}, region});
    }

    uint64_t len() const noexcept {
        uint64_t count;
        std::memcpy(&count, corbo_address_read(field_.stack, field_.address, 8, 8, 8), 8);
        return count;
    }

    uint64_t capacity(uint64_t stride) const noexcept {
        if (!stride) sequence_failure("invalid sequence stride");
        const auto bounds = corbo_position_binding(field_.stack, field_.address, 0);
        const auto limit = bounds.growth_limit.stack ? bounds.growth_limit : bounds.current;
        if (!limit.stack) sequence_failure("missing sequence position binding");
        return corbo_address_info(limit.stack, limit.address).size / stride;
    }

    CorboBinding element(uint64_t index, uint64_t stride, uint64_t align) const noexcept {
        const auto count = len();
        if (index >= count) sequence_failure("sequence index out of bounds");
        if (!stride || count > UINT64_MAX / stride) sequence_failure("sequence extent overflow");
        auto data = corbo_component_binding(field_.stack, field_.address, 0, count * stride, align);
        // Descriptors for immutable, exported spans may have no component entry.
        if (!data.stack) {
            uint64_t word;
            std::memcpy(&word, corbo_address_read(field_.stack, field_.address, 0, 8, 8), 8);
            data = {field_.stack, corbo_address_import(field_.stack, word, count * stride, align)};
        }
        return {data.stack, corbo_address_derive(data.stack, data.address, index * stride, stride, align)};
    }

    CorboBinding prepare(uint64_t bytes, uint64_t align) const noexcept {
        return corbo_position_prepare(field_.stack, field_.address, 0, bytes, align);
    }

    // Publish only after construction. The backing pointer stays fixed.
    void commit(CorboBinding slot, uint64_t count, uint64_t stride) const noexcept {
        if (!stride || count > UINT64_MAX / stride) sequence_failure("sequence extent overflow");
        const auto current = corbo_position_binding(field_.stack, field_.address, 0).current;
        const auto bytes = corbo_address_info(current.stack, current.address).size;
        const auto added = corbo_address_info(slot.stack, slot.address).size;
        const auto previous = len();
        if (previous > UINT64_MAX / stride || previous * stride != bytes ||
            added > UINT64_MAX - bytes || count * stride != bytes + added)
            sequence_failure("sequence initialized bounds mismatch");
        corbo_position_commit(field_.stack, field_.address, 0, slot);
        write_word(8, count);
    }

    // Run typed cleanup while the complete item and its child regions still exist.
    template<class Destroy>
    uint64_t drop_last(uint64_t stride, Destroy destroy) const noexcept {
        const auto count = len();
        if (!count || !stride || count > UINT64_MAX / stride)
            sequence_failure("drop_last on empty or invalid sequence");
        const auto pos = corbo_position_binding(field_.stack, field_.address, 0);
        if (!pos.growth_limit.stack) sequence_failure("position has no growth authority");
        if (corbo_address_info(pos.current.stack, pos.current.address).size != count * stride)
            sequence_failure("sequence initialized bounds mismatch");
        destroy(count - 1);
        corbo_position_shrink(field_.stack, field_.address, 0, stride);
        write_word(8, count - 1);
        return count - 1;
    }
};
} // namespace corbo::detail
