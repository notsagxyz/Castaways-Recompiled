// Mouse support for the language screen at boot (LanguageSel).
//
// The screen only reads the D-pad (up/down move through 7 languages, A confirms). Its Update
// (0x8023C020) is wrapped only to know when the screen is running and where its selection is
// (+0xD8). The emulated Wii Remote then steers that selection to the language under the mouse by
// pressing D-pad up/down, one step every other frame, so the game's own selection logic, sound
// and highlight do the work. A left click confirms only when it is on a language and the selection
// has reached it.

#include "abi_bridge.h"
#include "memory.h"

#include <atomic>
#include <chrono>
#include <cstdint>

extern "C" void func_8023C020(CpuContext* ctx);  // LanguageSel::Update()

namespace {
using Clock = std::chrono::steady_clock;

constexpr uint32_t kSelectedIndex = 0xD8;
constexpr int kLanguageCount = 7;
// Entries as fractions of the 16:9 picture, measured on the 1920x1080 screen: rows centred at
// 0.1435 + 0.0803 * i, flags and names between x 0.21 and 0.53.
constexpr float kFirstRowY = 0.1435f;
constexpr float kRowStep = 0.0803f;
constexpr float kRowHalfHeight = 0.04f;
constexpr float kMinX = 0.21f;
constexpr float kMaxX = 0.53f;

std::atomic<uint32_t> g_screen{0};
std::atomic<int64_t> g_lastUpdateNanos{0};

int g_target = -1;           // language the mouse asked for, until the selection reaches it
bool g_pressedLastFrame = false;

int64_t NowNanos() {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now().time_since_epoch()).count();
}

int EntryAt(float fx, float fy) {
    if (fx < kMinX || fx > kMaxX) {
        return -1;
    }
    for (int i = 0; i < kLanguageCount; ++i) {
        const float centre = kFirstRowY + kRowStep * static_cast<float>(i);
        if (fy >= centre - kRowHalfHeight && fy <= centre + kRowHalfHeight) {
            return i;
        }
    }
    return -1;
}
} // namespace

extern "C" void LanguageSel_Update_Castaway(CpuContext* ctx)
{
    g_screen.store(ctx->gpr[3], std::memory_order_relaxed);
    g_lastUpdateNanos.store(NowNanos(), std::memory_order_relaxed);
    func_8023C020(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x8023C020, LanguageSel_Update_Castaway, "LanguageSel_Update_Castaway");

// Called while building the emulated Wii Remote sample. `fx`/`fy` are the mouse position as a
// fraction of the picture (negative when outside it). Adds D-pad presses to `hold` and returns
// whether a left click may count as A this frame.
bool CastawayLanguageSelect_SteerToMouse(float fx, float fy, bool mouseMoved, uint32_t upBit, uint32_t downBit,
                                         uint32_t& hold)
{
    const uint32_t screen = g_screen.load(std::memory_order_relaxed);
    // The screen counts as open while its Update ran within the last 200 ms.
    if (screen == 0 || NowNanos() - g_lastUpdateNanos.load(std::memory_order_relaxed) > 200'000'000) {
        g_target = -1;
        return true;
    }
    const int hovered = EntryAt(fx, fy);
    if (mouseMoved && hovered >= 0) {
        g_target = hovered;
    }
    if ((hold & (upBit | downBit)) != 0) {
        g_target = -1;  // the keyboard or a controller is navigating
    }
    const int current = static_cast<int>(Memory::Read32(screen + kSelectedIndex));
    if (g_target >= 0 && g_target != current && current >= 0 && current < kLanguageCount) {
        // One press per two frames, so each counts as a new press.
        if (!g_pressedLastFrame) {
            hold |= g_target < current ? upBit : downBit;
        }
        g_pressedLastFrame = !g_pressedLastFrame;
        return false;
    }
    g_pressedLastFrame = false;
    g_target = -1;
    return hovered >= 0 && hovered == current;
}
