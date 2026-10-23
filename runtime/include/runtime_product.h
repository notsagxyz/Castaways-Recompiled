#pragma once

#include <cstdint>
#include <string_view>

namespace RuntimeProduct {

// Disc identity of the supported game, The Sims 2: Castaway (PAL). The game and
// maker codes come from the disc header (boot.bin, "R42P69"); the title ID that
// names the game's NAND data directory comes from the partition TMD
// (00010000-52343250).
inline constexpr uint32_t kGameCode = 0x52343250u; // "R42P"
inline constexpr uint16_t kMakerCode = 0x3639u;    // "69"
inline constexpr uint32_t kTitleIdHi = 0x00010000u;
inline constexpr uint32_t kTitleIdLo = kGameCode;

struct Descriptor {
    // Window title, dialogs and the settings overlay.
    std::string_view displayName;
    // The game the runtime is built for (Discord Rich Presence details line).
    std::string_view gameTitle;
};

// Defined by the product source the executable links (src/product/base_product.cpp).
const Descriptor& Active() noexcept;

} // namespace RuntimeProduct
