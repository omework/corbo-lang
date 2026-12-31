// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once
#include <corbo/runtime.hpp>
#include <corbo/sequence.hpp>
#include <string_view>

namespace corbo {

// Specialize for a concrete Corbo layout. An unrelated C++ class never
// acquires a Corbo representation just because its sizeof happens to fit.
template<class T, class = void> struct VectorItem;

template<class T>
struct VectorItem<T, std::enable_if_t<
    std::is_same_v<T, int8_t> || std::is_same_v<T, uint8_t> ||
    std::is_same_v<T, int16_t> || std::is_same_v<T, uint16_t> ||
    std::is_same_v<T, int32_t> || std::is_same_v<T, uint32_t> ||
    std::is_same_v<T, int64_t> || std::is_same_v<T, uint64_t> ||
    std::is_same_v<T, float> || std::is_same_v<T, double> || std::is_same_v<T, bool>>> {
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

// The std String's sole inline content is its byte sequence. The caller
// supplies valid UTF-8. Never attach a native temporary's storage to a slot.
class String;
template<> struct VectorItem<String> {
    static constexpr uint64_t stride = detail::Sequence::size;
    static constexpr uint64_t alignment = detail::Sequence::alignment;

    static void construct(CorboBinding slot, std::string_view utf8, uint64_t bytes) noexcept {
        auto region = corbo_reserve_item_region(slot.stack, slot.address, bytes, 1, 1);
        detail::Sequence data(slot);
        data.initialize({slot.stack, region});
        if (utf8.empty()) return;
        auto dst = data.prepare(utf8.size(), 1);
        std::memcpy(corbo_address_access(dst.stack, dst.address, 0, utf8.size(), 1),
                    utf8.data(), utf8.size());
        data.commit(dst, utf8.size(), 1);
    }

    static void construct(CorboBinding slot, const char* utf8, uint64_t bytes) noexcept {
        construct(slot, std::string_view(utf8), bytes);
    }

    static std::string_view map(CorboBinding slot) noexcept {
        const auto size = detail::Sequence(slot).len();
        if (!size) return {};
        const auto data = corbo_component_binding(slot.stack, slot.address, 0, size, 1);
        return {static_cast<const char*>(corbo_address_read(data.stack, data.address, 0, size, 1)), size};
    }

    // Shrinking the parent position retires the slot's attached byte region.
    static void destroy(CorboBinding) noexcept {}
};

template<class T> class Vector;

// A binding copy still designates the original descriptor. The caller
// must keep both the descriptor and backing alive.
template<class T>
class VectorAccess {
    friend class Vector<T>;
    using Item = VectorItem<T>;
    static constexpr uint64_t stride = Item::stride;
    static_assert(stride > 0 && Item::alignment > 0 && stride % Item::alignment == 0);
    detail::Sequence data_;

    explicit VectorAccess(CorboBinding field) noexcept : data_(field) {}

public:
    VectorAccess(const VectorAccess&) = default;
    VectorAccess& operator=(const VectorAccess&) = delete;

    CorboBinding binding() const noexcept { return data_.binding(); }
    uint64_t len() const noexcept { return data_.len(); }
    uint64_t capacity() const noexcept { return data_.capacity(stride); }
    bool is_empty() const noexcept { return len() == 0; }

    decltype(auto) index(uint64_t i) const noexcept {
        return Item::map(data_.element(i, stride, Item::alignment));
    }

    template<class... Args>
    void push(Args&&... args) noexcept {
        const auto count = len();
        if (count >= UINT64_MAX / stride) detail::sequence_failure("sequence extent overflow");
        auto slot = data_.prepare(stride, Item::alignment);
        static_assert(noexcept(Item::construct(slot, std::forward<Args>(args)...)));
        Item::construct(slot, std::forward<Args>(args)...);
        data_.commit(slot, count + 1, stride);
    }

    uint64_t drop_last() noexcept {
        return data_.drop_last(stride, [this](uint64_t last) noexcept {
            auto slot = data_.element(last, stride, Item::alignment);
            static_assert(noexcept(Item::destroy(slot)));
            Item::destroy(slot);
        });
    }

    void clear() noexcept {
        while (!is_empty()) drop_last();
    }
};

template<class T>
class Vector final : public VectorAccess<T> {
    using Item = VectorItem<T>;
    Reservation descriptor_;
    Reservation region_;

    // Match the planner's one-cell forbidden tail plus end padding.
    static uint64_t tail(uint64_t bytes) noexcept {
        if (!bytes) detail::sequence_failure("vector requires a region size in bytes");
        const auto padding = (Item::alignment - bytes % Item::alignment) % Item::alignment;
        if (Item::stride > UINT64_MAX - padding) detail::sequence_failure("sequence extent overflow");
        return Item::stride + padding;
    }

public:
    static VectorAccess<T> attach(CorboBinding field) noexcept {
        return VectorAccess<T>(field);
    }

    explicit Vector(const Attachment& runtime) noexcept
        : Vector(runtime, runtime.context.region_size) {}

    Vector(const Attachment& runtime, uint64_t region_bytes) noexcept
        : VectorAccess<T>(CorboBinding{}),
          descriptor_(runtime.reserve(detail::Sequence::size, detail::Sequence::alignment)),
          region_(runtime.reserve(region_bytes, Item::alignment, tail(region_bytes))) {
        this->data_ = detail::Sequence(descriptor_.binding());
        this->data_.initialize(region_.binding());
    }

    ~Vector() noexcept { this->clear(); }
};
} // namespace corbo
