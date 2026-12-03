// PC wording for the tutorial lines that talk about the Wii Remote and the Nunchuk.
//
// Every Apt text box lays its text out through AptParagraph::Build, which gets the final string
// (variables filled in, <BUTTON_xx> tags still there). The wrapper below rewrites the Wii phrases
// in that string before Build sees it: "point the Wii Remote away" becomes leaving the mouse still
// (wii_remote_input.cpp sends the pointer away after 1.5 s), "point at the screen" becomes moving
// the mouse, the Nunchuk becomes the keyboard and tilting it to choose an action becomes the
// mouse wheel (castaway_action_menu.cpp). Only short phrases are matched, so the game's own
// text stays in the game files. English and Spanish for now. It follows the Options choice
// "On-screen buttons": with the Wii buttons the game's text is left alone.
//
// The rewritten string goes to guest memory from the game's own operator new[], once per distinct
// result, and is kept: Build may keep pointers into it, and there are only a few such lines.

#include "abi_bridge.h"
#include "castaway_button_icons.h"
#include "memory.h"

#include <array>
#include <cstdint>
#include <mutex>
#include <string>
#include <string_view>
#include <unordered_map>

extern "C" void func_80202838(CpuContext* ctx);  // AptParagraph::Build(..., unsigned short* text)

namespace {
constexpr uint32_t kOperatorNewArray = 0x8025B670u;  // operator new[](unsigned long)
constexpr size_t kMaxChars = 4096;

struct Rule {
    std::u16string_view from;  // a space here matches a space or the game's "_" (non-breaking)
    std::u16string_view to;
};

// Longest phrases first: a rule never sees text an earlier rule wrote.
constexpr std::array kRules = {
    // English
    Rule{u"Point the Wii Remote away from the screen", u"Leave the mouse still for a moment"},
    Rule{u"Point the Wii Remote at the screen", u"Move the mouse"},
    Rule{u"point the Wii Remote at the screen", u"move the mouse"},
    Rule{u"with the Wii Remote is pointed at the screen", u"when the mouse moves"},
    Rule{u"when the Wii Remote is pointed at the screen", u"when the mouse moves"},
    Rule{u"when the Wii Remote is pointed away", u"when the mouse is left still"},
    Rule{u"with the Wii Remote pointed away", u"with the mouse left still"},
    Rule{u"The Wii Remote is for", u"The mouse is for"},
    Rule{u"mostly with the Nunchuk", u"mostly with the keyboard"},
    Rule{u"Tilt the Nunchuk up and down", u"Turn the mouse wheel"},
    Rule{u"tilt the Nunchuk up or down", u"turn the mouse wheel"},
    Rule{u"tilt the Nunchuck up or down", u"turn the mouse wheel"},
    // Spanish
    Rule{u"Apunta con el mando de Wii fuera de la pantalla", u"Deja el ratón quieto un momento"},
    Rule{u"cuando el mando de Wii apunta fuera de la pantalla", u"cuando dejas el ratón quieto"},
    Rule{u"cuando el mando de Wii apunta a la pantalla", u"cuando mueves el ratón"},
    Rule{u"con el mando de Wii apuntando en otra dirección", u"con el ratón quieto"},
    Rule{u"apunta con el mando de Wii a la pantalla", u"mueve el ratón"},
    Rule{u"apunta a la pantalla con el mando de Wii", u"mueve el ratón"},
    Rule{u"El mando de Wii se emplea", u"El ratón se emplea"},
    Rule{u"con el mando de Wii y", u"con el ratón y"},
    Rule{u"básicamente con el Nunchuk", u"básicamente con el teclado"},
    Rule{u"Inclina el Nunchuk hacia delante y hacia atrás", u"Gira la rueda del ratón"},
    Rule{u"inclina el Nunchuk hacia delante o hacia atrás", u"gira la rueda del ratón"},
    // Every language: the small C sits on a blue ball drawn by a second texture that the
    // keyboard picture does not replace; the plain C (0x0C) is the same button.
    Rule{u"<BUTTON_22>", u"<BUTTON_0C>"},
};

bool MatchAt(const std::u16string& text, size_t at, std::u16string_view pattern) {
    if (at + pattern.size() > text.size()) return false;
    for (size_t i = 0; i < pattern.size(); ++i) {
        const char16_t c = text[at + i];
        if (pattern[i] == u' ' ? (c != u' ' && c != u'_') : c != pattern[i]) return false;
    }
    return true;
}

bool Rewrite(std::u16string& text) {
    bool changed = false;
    for (const Rule& rule : kRules) {
        for (size_t at = 0; at + rule.from.size() <= text.size();) {
            if (MatchAt(text, at, rule.from)) {
                text.replace(at, rule.from.size(), rule.to);
                at += rule.to.size();
                changed = true;
            } else {
                ++at;
            }
        }
    }
    return changed;
}

// Quick filter: every rule names the Wii Remote, the Nunchuk or the small C button.
bool MayMatch(const std::u16string& text) {
    return text.find(u"Wii") != std::u16string::npos || text.find(u"Nunchuk") != std::u16string::npos ||
           text.find(u"Nunchuck") != std::u16string::npos || text.find(u"<BUTTON_22>") != std::u16string::npos;
}

std::mutex g_mutex;
// Source text -> guest copy of its rewrite (0 = nothing to change).
std::unordered_map<std::u16string, uint32_t> g_rewrites;

uint32_t GuestCopy(CpuContext* ctx, const std::u16string& text) {
    CpuContext call = *ctx;
    call.gpr[3] = static_cast<uint32_t>((text.size() + 1) * 2);
    InvokeIndirectCpu(kOperatorNewArray, &call);
    const uint32_t address = call.gpr[3];
    if (address == 0) return 0;
    for (size_t i = 0; i < text.size(); ++i) {
        Memory::Write16(address + static_cast<uint32_t>(i * 2), static_cast<uint16_t>(text[i]));
    }
    Memory::Write16(address + static_cast<uint32_t>(text.size() * 2), 0);
    return address;
}

// The rewritten copy of the guest string at `address`, or 0 to keep it.
uint32_t Replacement(CpuContext* ctx, uint32_t address) {
    std::u16string text;
    for (size_t i = 0; i < kMaxChars; ++i) {
        const uint16_t c = Memory::Read16(address + static_cast<uint32_t>(i * 2));
        if (c == 0) break;
        text.push_back(static_cast<char16_t>(c));
    }
    if (!MayMatch(text)) return 0;
    std::lock_guard<std::mutex> lock(g_mutex);
    if (const auto it = g_rewrites.find(text); it != g_rewrites.end()) return it->second;
    std::u16string rewritten = text;
    const uint32_t copy = Rewrite(rewritten) ? GuestCopy(ctx, rewritten) : 0;
    g_rewrites.emplace(std::move(text), copy);
    return copy;
}
} // namespace

extern "C" void AptParagraph_Build_Castaway(CpuContext* ctx) {
    const uint32_t text = ctx->gpr[8];
    if (text != 0 && CastawayButtonIcons::Enabled()) {
        try {
            if (const uint32_t copy = Replacement(ctx, text)) {
                ctx->gpr[8] = copy;
            }
        } catch (const Memory::AccessViolation&) {
        }
    }
    func_80202838(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x80202838, AptParagraph_Build_Castaway, "AptParagraph_Build_Castaway");
