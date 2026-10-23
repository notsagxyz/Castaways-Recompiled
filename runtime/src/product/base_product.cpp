#include "runtime_product.h"

namespace RuntimeProduct {

const Descriptor& Active() noexcept {
    static constexpr Descriptor descriptor{
        "Castaways Recompiled",
        "The Sims 2: Castaway",
    };
    return descriptor;
}

} // namespace RuntimeProduct
