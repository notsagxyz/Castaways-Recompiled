// Choosing among an object's actions with the mouse wheel.
//
// On the Wii the action list ("Pick up", "Eat", ...) follows the Nunchuk's tilt:
// WiiMoteToMenuInteractor::CheckForNunchukDpadEmulation runs every frame while the list is open
// and turns the tilt angle into the highlighted row. A keyboard has no tilt, so with the PC
// controls ("On-screen buttons: Keyboard and mouse") the wheel moves the highlight one row per
// notch instead, and while the list is open the wheel does not zoom the camera.

#include "castaway_action_menu.h"

#include "abi_bridge.h"
#include "castaway_button_icons.h"
#include "memory.h"

#include <SDL3/SDL_timer.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>

extern "C" void func_8005EC8C(CpuContext* ctx);  // WiiMoteToMenuInteractor::CheckForNunchukDpadEmulation

namespace {
// The list counts as open this long after the game last asked for the tilt.
constexpr uint64_t kOpenGraceMs = 150;
std::atomic<uint64_t> g_lastAskedMs{0};
std::atomic<float> g_wheel{0.0f};
} // namespace

namespace CastawayActionMenu {
bool Open() noexcept {
    const uint64_t asked = g_lastAskedMs.load(std::memory_order_relaxed);
    return asked != 0 && SDL_GetTicks() - asked < kOpenGraceMs;
}

void AddWheel(float notches) noexcept {
    float current = g_wheel.load(std::memory_order_relaxed);
    while (!g_wheel.compare_exchange_weak(current, current + notches, std::memory_order_relaxed)) {
    }
}
} // namespace CastawayActionMenu

// (this: current row at +0, controller, row count, out: row, reversed). Returns true when the
// highlighted row changed.
extern "C" void WiiMoteToMenuInteractor_CheckForNunchukDpadEmulation_Castaway(CpuContext* ctx) {
    if (!CastawayButtonIcons::Enabled()) {
        func_8005EC8C(ctx);
        return;
    }
    const uint64_t now = SDL_GetTicks();
    const bool justOpened = !CastawayActionMenu::Open();
    g_lastAskedMs.store(now, std::memory_order_relaxed);
    if (justOpened) g_wheel.store(0.0f, std::memory_order_relaxed);  // notches from before the list

    const uint32_t self = ctx->gpr[3];
    const uint32_t count = ctx->gpr[5];
    const uint32_t out = ctx->gpr[6];
    ctx->gpr[3] = 0;
    if (count == 0) return;

    // Whole notches only; a smooth-scrolling wheel builds them up.
    float wheel = g_wheel.load(std::memory_order_relaxed);
    const int steps = static_cast<int>(std::trunc(wheel));
    if (steps == 0) return;
    while (!g_wheel.compare_exchange_weak(wheel, wheel - static_cast<float>(steps), std::memory_order_relaxed)) {
    }
    try {
        const int current = static_cast<int>(std::min(Memory::Read32(self), count - 1));
        // Wheel forward moves the highlight up the list (towards row 0).
        const int next = std::clamp(current - steps, 0, static_cast<int>(count) - 1);
        if (next == current) return;
        Memory::Write32(self, static_cast<uint32_t>(next));
        if (out != 0) Memory::Write32(out, static_cast<uint32_t>(next));
        ctx->gpr[3] = 1;
    } catch (const Memory::AccessViolation&) {
    }
}
REGISTER_NATIVE_FUNCTION_AS(0x8005EC8C, WiiMoteToMenuInteractor_CheckForNunchukDpadEmulation_Castaway,
                            "WiiMoteToMenuInteractor_CheckForNunchukDpadEmulation_Castaway");
