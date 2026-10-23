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

enum class Kind {
    BaseGame,
    RetroRewind,
};

struct Descriptor {
    Kind kind;
    // Window title, dialogs and the settings overlay.
    std::string_view displayName;
    // The game the runtime is built for (Discord Rich Presence details line).
    std::string_view gameTitle;
};

// Each public executable links exactly one small provider definition. Keeping
// this selection out of target-wide preprocessor definitions lets the native
// runtime be compiled once and shared by every product.
const Descriptor& Active() noexcept;

inline bool IsRetroRewind() noexcept {
    return Active().kind == Kind::RetroRewind;
}

} // namespace RuntimeProduct
