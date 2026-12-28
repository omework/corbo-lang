#include "geometry/rectangle.hpp"

std::int64_t multiply(std::int64_t, std::int64_t) noexcept;

std::int64_t geometry::area(std::int64_t width, std::int64_t height) noexcept {
    return multiply(width, height);
}
