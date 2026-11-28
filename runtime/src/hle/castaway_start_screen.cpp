// "Press any key or click" on the start screen (PC only).
//
// The start screen waits for the Wii Remote's A button under a "Press the A Button" line drawn
// by StartScreenVars::DrawPressStart (0x801769CC). That function is redone here with the same
// font, size, colour and position, but with a PC line in the language the player picked at boot
// (EQuickdataManager +0xD44). StartScreenStartState::Update (0x80176DF8) is wrapped only to know
// when the screen is up; while it is, the emulated Wii Remote (wii_remote_input.cpp) turns any
// key or mouse button into A. Addresses and offsets are from the decompilation.

#include "abi_bridge.h"
#include "memory.h"

#include <atomic>
#include <chrono>
#include <cstdint>
#include <string_view>


extern "C" void func_80176DF8(CpuContext* ctx);  // StartScreenStartState::Update(float)
extern "C" void func_802DD764(CpuContext* ctx);  // ERFont::SetSize(float, float, bool)
extern "C" void func_802E019C(CpuContext* ctx);  // ERFont::Select(ERC*)
extern "C" void func_8002F92C(CpuContext* ctx);  // ERFont::SetColor(const EVec4&)
extern "C" void func_802DFF18(CpuContext* ctx);  // ERFont::DrawDs(ERC*, const u16*, const EVec2&, ...)

namespace {
constexpr uint32_t kGlobalsFont = 0x8049B6C0 + 0x1B8;  // _globals: the ERFont for this line
constexpr uint32_t kCurrentLanguage = 0x8051C430 + 0xD44;  // _quickdataman.m_currentLanguage
constexpr uint32_t kVarsShowPressStart = 0x0C;          // StartScreenVars: the line is shown
constexpr uint32_t kPressStartColor = 0x804939C0;       // s_press_start_color (EVec4)
constexpr uint32_t kPressStartPosition = 0x805DBA48;    // s_press_start_position (EVec2)
constexpr uint32_t kFontWidth = 0x805DD83C;             // the constants DrawPressStart passes
constexpr uint32_t kFontHeight = 0x805DD7F8;
constexpr uint32_t kDrawScale = 0x805DD840;
constexpr uint32_t kAlignCentre = 2;

std::atomic<int64_t> g_startScreenUpdateNanos{0};

int64_t StartScreenNowNanos() {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(
               std::chrono::steady_clock::now().time_since_epoch())
        .count();
}

// The language ids of the boot language screen (s_languageMenu).
std::u16string_view PressAnyKeyText(uint32_t language) {
    switch (language) {
    case 2: return u"Appuie sur une touche ou clique";
    case 3: return u"Drücke eine Taste oder klicke";
    case 4: return u"Premi un tasto o fai clic";
    case 5: return u"Pulsa cualquier tecla o haz clic";
    case 6: return u"Druk op een toets of klik";
    case 13: return u"Prima uma tecla ou clique";
    default: return u"Press any key or click";
    }
}
} // namespace

extern "C" void StartScreenStartState_Update_Castaway(CpuContext* ctx)
{
    g_startScreenUpdateNanos.store(StartScreenNowNanos(), std::memory_order_relaxed);
    func_80176DF8(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x80176DF8, StartScreenStartState_Update_Castaway, "StartScreenStartState_Update_Castaway");

// StartScreenVars::DrawPressStart(ERC*) const, with the PC line.
extern "C" void StartScreenVars_DrawPressStart_Castaway(CpuContext* ctx)
{
    const uint32_t vars = ctx->gpr[3];
    const uint32_t erc = ctx->gpr[4];
    if (Memory::Read8(vars + kVarsShowPressStart) == 0) {
        return;
    }
    const uint32_t font = Memory::Read32(kGlobalsFont);
    const double height = Memory::ReadFloat32(kFontHeight);

    ctx->gpr[3] = font;
    ctx->fpr[1].d = Memory::ReadFloat32(kFontWidth);
    ctx->fpr[2].d = height;
    ctx->gpr[4] = 1;
    func_802DD764(ctx);
    ctx->gpr[3] = font;
    ctx->gpr[4] = erc;
    func_802E019C(ctx);
    ctx->gpr[3] = font;
    ctx->gpr[4] = kPressStartColor;
    func_8002F92C(ctx);

    // The text goes on the guest stack, below a frame of our own, as big-endian UTF-16.
    const std::u16string_view text = PressAnyKeyText(Memory::Read32(kCurrentLanguage));
    const uint32_t savedSp = ctx->gpr[1];
    const uint32_t textAddress = (savedSp - 2 * static_cast<uint32_t>(text.size() + 1) - 0x10) & ~0xFu;
    for (size_t i = 0; i < text.size(); ++i) {
        Memory::Write16(textAddress + 2 * static_cast<uint32_t>(i), static_cast<uint16_t>(text[i]));
    }
    Memory::Write16(textAddress + 2 * static_cast<uint32_t>(text.size()), 0);
    const uint32_t sp = textAddress - 0x20;
    Memory::Write32(sp, savedSp);  // back chain
    ctx->gpr[1] = sp;
    ctx->gpr[3] = font;
    ctx->gpr[4] = erc;
    ctx->gpr[5] = textAddress;
    ctx->gpr[6] = kPressStartPosition;
    ctx->gpr[7] = kAlignCentre;
    ctx->gpr[8] = 0;
    ctx->gpr[9] = 0;
    ctx->gpr[10] = 1;
    ctx->fpr[1].d = Memory::ReadFloat32(kDrawScale);
    ctx->fpr[2].d = height;
    func_802DFF18(ctx);
    ctx->gpr[1] = savedSp;
}
REGISTER_NATIVE_FUNCTION_AS(0x801769CC, StartScreenVars_DrawPressStart_Castaway, "StartScreenVars_DrawPressStart_Castaway");

// True while the start screen runs (its Update ran within the last 200 ms).
bool CastawayStartScreen_IsActive() noexcept
{
    const int64_t last = g_startScreenUpdateNanos.load(std::memory_order_relaxed);
    return last != 0 && StartScreenNowNanos() - last < 200'000'000;
}
