// The Sims 2: Castaway in-game Options panel.
//
// The main menu's "Credits" signpost becomes "Options": MMUTarget's label
// lookup is wrapped to rewrite the localized "Credits" string, and
// MMUTarget::OnButtonSelect is wrapped so that choice opens this panel over the
// island instead of starting the credits; the signposts are hidden and shown
// again with the menu's own mmuHide/mmuShow calls. While the panel is open, and for a
// few frames after it closes, the emulated Wii Remote is held neutral so the
// click that closed it does not reach the menu.

#include "abi_bridge.h"
#include "castaway_camera.h"
#include "castaway_button_icons.h"
#include "keyboard_bindings.h"
#include "memory.h"
#include "runtime_config.h"
#include "settings_overlay.h"

#include <aurora/aurora.h>
#include <aurora/gfx.h>
#include <imgui.h>
#include <utility>
#include <SDL3/SDL_keyboard.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <string>

uint32_t CastawayOptions_TargetFps() noexcept;
void CastawayOptions_SetPerPixelLighting(bool enabled) noexcept;
void VI_HLE_RefreshRetraceInterval();

namespace {

std::atomic<bool> g_open{false};
std::atomic<int> g_settleFrames{0};
std::atomic<bool> g_menuHidden{false};  // mmuHide issued; mmuShow pending on close
std::atomic<bool> g_spanish{false};
std::atomic<uint32_t> g_targetFps{0};
std::atomic<bool> g_targetFpsLoaded{false};
ImFont* g_titleFont = nullptr;
ImFont* g_bodyFont = nullptr;

// KPAD reads held neutral after closing, so the closing click stays in the panel.
constexpr int kSettleFrames = 8;

const char* Text(const char* english, const char* spanish) {
    return g_spanish.load(std::memory_order_relaxed) ? spanish : english;
}

// Palette sampled from the game's own dialogs (teal panels, navy text, green
// confirm buttons).
constexpr ImU32 kPanelTop = IM_COL32(222, 242, 242, 250);
constexpr ImU32 kPanelBottom = IM_COL32(176, 218, 220, 250);
constexpr ImU32 kPanelBorder = IM_COL32(74, 140, 148, 255);
constexpr ImU32 kPanelInnerBorder = IM_COL32(244, 252, 252, 255);
constexpr ImVec4 kNavy = ImVec4(0.12f, 0.16f, 0.40f, 1.0f);
constexpr ImVec4 kPill = ImVec4(0.94f, 0.98f, 0.98f, 1.0f);
constexpr ImVec4 kPillHover = ImVec4(0.80f, 0.93f, 0.70f, 1.0f);
constexpr ImVec4 kPillActive = ImVec4(0.62f, 0.84f, 0.42f, 1.0f);
constexpr ImVec4 kDone = ImVec4(0.60f, 0.84f, 0.38f, 1.0f);
constexpr ImVec4 kDoneHover = ImVec4(0.70f, 0.90f, 0.48f, 1.0f);

// Reads an unsigned [video] key from Config.toml, or `fallback` when missing or malformed.
uint32_t ReadConfiguredUint(const char* name, uint32_t fallback) {
    std::ifstream input(RuntimeConfigFile::ResolveConfigPath());
    std::string line;
    while (std::getline(input, line)) {
        const auto key = line.find(name);
        const auto equals = line.find('=');
        if (key != std::string::npos && equals != std::string::npos && key < equals) {
            try {
                return static_cast<uint32_t>(std::stoul(line.substr(equals + 1)));
            } catch (...) {
                return fallback;
            }
        }
    }
    return fallback;
}

// [video] castaway_ppl: 1 = per-pixel lighting. Changes apply at once (the first draws of each
// kind compile their shaders again).
bool g_pplChoice = false;

// [video] castaway_fps in Config.toml: 0 = the game's own 50 Hz; missing = kDefaultFps.
constexpr uint32_t kDefaultFps = 100;
uint32_t ReadConfiguredFps() {
    std::ifstream input(RuntimeConfigFile::ResolveConfigPath());
    std::string line;
    while (std::getline(input, line)) {
        const auto key = line.find("castaway_fps");
        const auto equals = line.find('=');
        if (key != std::string::npos && equals != std::string::npos && key < equals) {
            try {
                return static_cast<uint32_t>(std::stoul(line.substr(equals + 1)));
            } catch (...) {
                return kDefaultFps;
            }
        }
    }
    return kDefaultFps;
}

void SetTargetFps(uint32_t fps);

// The panel's two pages: the settings, and the keyboard keys (Controls).
enum class Page { Settings, Controls };
Page g_page = Page::Settings;

// A key slot waiting for a key press on the Controls page.
struct KeyCapture {
    bool active = false;
    KeyboardBindings::Action action = KeyboardBindings::Action::A;
    size_t slot = 0;
    std::array<bool, SDL_SCANCODE_COUNT> held{};  // keys already down when the capture started
};
KeyCapture g_capture;
bool g_captureEndedThisFrame = false;  // its Escape/Backspace must not also go back a page

void Close() {
    g_capture.active = false;
    g_page = Page::Settings;
    g_open.store(false, std::memory_order_release);
    g_settleFrames.store(kSettleFrames, std::memory_order_release);
}

// One "label   < value >" row. Returns -1/+1 when an arrow was pressed.
int ChoiceRow(const char* id, const char* label, const char* value, float scale) {
    ImGui::PushID(id);
    const float rowHeight = 58.0f * scale;
    const float arrow = 52.0f * scale;
    const float valueWidth = 360.0f * scale;
    const float right = ImGui::GetContentRegionAvail().x;
    const ImVec2 start = ImGui::GetCursorPos();

    ImGui::SetCursorPos(ImVec2(start.x + 12.0f * scale, start.y + (rowHeight - ImGui::GetTextLineHeight()) * 0.5f));
    ImGui::TextColored(kNavy, "%s", label);

    int delta = 0;
    const float x0 = start.x + right - (arrow * 2.0f + valueWidth + 16.0f * scale);
    ImGui::SetCursorPos(ImVec2(x0, start.y + (rowHeight - arrow) * 0.5f));
    if (ImGui::Button("<", ImVec2(arrow, arrow))) delta = -1;
    ImGui::SameLine(0.0f, 8.0f * scale);
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, kPill);
    ImGui::PushStyleColor(ImGuiCol_ButtonActive, kPill);
    ImGui::Button(value, ImVec2(valueWidth, arrow));
    ImGui::PopStyleColor(2);
    ImGui::SameLine(0.0f, 8.0f * scale);
    if (ImGui::Button(">", ImVec2(arrow, arrow))) delta = +1;

    ImGui::SetCursorPos(ImVec2(start.x, start.y + rowHeight + 10.0f * scale));
    ImGui::PopID();
    return delta;
}

// Polls the keyboard for the capture in progress: Escape cancels, Delete clears the slot, any
// other newly pressed key (F10 stays reserved for the debug panel) is bound.
void UpdateKeyCapture() {
    if (!g_capture.active) {
        return;
    }
    int count = 0;
    const bool* keys = SDL_GetKeyboardState(&count);
    if (keys == nullptr) {
        return;
    }
    for (int i = 1; i < std::min(count, static_cast<int>(SDL_SCANCODE_COUNT)); ++i) {
        const bool pressed = keys[i] && !g_capture.held[static_cast<size_t>(i)];
        g_capture.held[static_cast<size_t>(i)] = keys[i];
        if (!pressed || i == SDL_SCANCODE_F10) {
            continue;
        }
        if (i != SDL_SCANCODE_ESCAPE) {
            KeyboardBindings::SetKey(g_capture.action, g_capture.slot,
                                     i == SDL_SCANCODE_DELETE ? SDL_SCANCODE_UNKNOWN : static_cast<SDL_Scancode>(i));
        }
        g_capture.active = false;
        g_captureEndedThisFrame = true;
        return;
    }
}

void StartKeyCapture(KeyboardBindings::Action action, size_t slot) {
    g_capture.active = true;
    g_capture.action = action;
    g_capture.slot = slot;
    int count = 0;
    const bool* keys = SDL_GetKeyboardState(&count);
    for (int i = 0; i < std::min(count, static_cast<int>(SDL_SCANCODE_COUNT)); ++i) {
        g_capture.held[static_cast<size_t>(i)] = keys != nullptr && keys[i];
    }
}

void DrawControlsPage(float scale, const ImVec2& size) {
    UpdateKeyCapture();
    ImGui::TextColored(kNavy, "%s",
                       Text("Mouse: left button = A, back button = B, right button + drag = free camera, wheel = distance, middle button = game camera. "
                            "Leave the mouse still for a second and a half to point the Wii Remote away from the screen.",
                            "Mouse: botón izquierdo = A, botón atrás = B, botón derecho + arrastrar = cámara libre, rueda = distancia, botón del medio = cámara del juego. "
                            "Dejá el mouse quieto un segundo y medio para apuntar el Wii Remote fuera de la pantalla."));
    ImGui::TextColored(kNavy, "%s",
                       Text("Click a key to change it: Delete clears it, Escape cancels.",
                            "Hacé clic en una tecla para cambiarla: Supr la borra, Esc cancela."));
    ImGui::Spacing();
    // Button pictures in tutorials and hints: the keys and mouse below, or the game's Wii buttons.
    const bool pcIcons = CastawayButtonIcons::Enabled();
    if (ChoiceRow("icons", Text("On-screen buttons", "Botones en pantalla"),
                  pcIcons ? Text("Keyboard and mouse", "Teclado y mouse") : Text("Wii", "Wii"), scale)) {
        CastawayButtonIcons::SetEnabled(!pcIcons);
    }
    const float listHeight = size.y - ImGui::GetCursorPosY() - 150.0f * scale;
    ImGui::PushStyleColor(ImGuiCol_ChildBg, IM_COL32(0, 0, 0, 0));
    if (ImGui::BeginChild("##keys", ImVec2(0.0f, listHeight), ImGuiChildFlags_None)) {
        const bool spanish = g_spanish.load(std::memory_order_relaxed);
        const float keyWidth = 230.0f * scale;
        for (size_t i = 0; i < KeyboardBindings::kActionCount; ++i) {
            const auto action = static_cast<KeyboardBindings::Action>(i);
            ImGui::PushID(static_cast<int>(i));
            ImGui::AlignTextToFramePadding();
            ImGui::TextColored(kNavy, "%s", KeyboardBindings::Label(action, spanish));
            const auto keys = KeyboardBindings::Keys(action);
            for (size_t slot = 0; slot < KeyboardBindings::kKeysPerAction; ++slot) {
                ImGui::SameLine(ImGui::GetContentRegionAvail().x + ImGui::GetCursorStartPos().x -
                                (KeyboardBindings::kKeysPerAction - slot) * (keyWidth + 8.0f * scale));
                const bool capturing = g_capture.active && g_capture.action == action && g_capture.slot == slot;
                const char* name = keys[slot] == SDL_SCANCODE_UNKNOWN ? "-" : SDL_GetScancodeName(keys[slot]);
                ImGui::PushID(static_cast<int>(slot));
                if (ImGui::Button(capturing ? Text("Press a key...", "Apretá una tecla...") : name,
                                  ImVec2(keyWidth, 0.0f)) &&
                    !g_capture.active) {
                    StartKeyCapture(action, slot);
                }
                ImGui::PopID();
            }
            ImGui::PopID();
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleColor();

    const ImVec2 buttonSize(300.0f * scale, 64.0f * scale);
    ImGui::SetCursorPos(ImVec2(size.x * 0.5f - buttonSize.x - 12.0f * scale, size.y - buttonSize.y - 40.0f * scale));
    if (ImGui::Button(Text("Reset to defaults", "Valores por defecto"), buttonSize)) {
        g_capture.active = false;
        KeyboardBindings::ResetToDefaults();
    }
    ImGui::SameLine(0.0f, 24.0f * scale);
    ImGui::PushStyleColor(ImGuiCol_Button, kDone);
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, kDoneHover);
    ImGui::PushStyleColor(ImGuiCol_ButtonActive, kPillActive);
    if (ImGui::Button(Text("Back", "Volver"), buttonSize)) {
        g_capture.active = false;
        g_page = Page::Settings;
    }
    ImGui::PopStyleColor(3);
}

void DrawPanel() {
    const ImGuiIO& io = ImGui::GetIO();
    const float scale = std::clamp(io.DisplaySize.y / 1080.0f, 0.5f, 3.0f);
    const ImVec2 size(1000.0f * scale, 1010.0f * scale);
    const ImVec2 pos((io.DisplaySize.x - size.x) * 0.5f, (io.DisplaySize.y - size.y) * 0.5f);

    ImGui::SetNextWindowPos(pos, ImGuiCond_Always);
    ImGui::SetNextWindowSize(size, ImGuiCond_Always);
    ImGui::SetNextWindowFocus();
    ImGui::PushStyleColor(ImGuiCol_WindowBg, IM_COL32(0, 0, 0, 0));
    ImGui::PushStyleColor(ImGuiCol_Border, IM_COL32(0, 0, 0, 0));
    ImGui::PushStyleColor(ImGuiCol_Text, kNavy);
    ImGui::PushStyleColor(ImGuiCol_Button, kPill);
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, kPillHover);
    ImGui::PushStyleColor(ImGuiCol_ButtonActive, kPillActive);
    ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, 18.0f * scale);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(48.0f * scale, 36.0f * scale));
    constexpr ImGuiWindowFlags kFlags = ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_NoMove |
                                        ImGuiWindowFlags_NoSavedSettings | ImGuiWindowFlags_NoScrollWithMouse;
    if (ImGui::Begin("##castaway_options", nullptr, kFlags)) {
        ImDrawList* draw = ImGui::GetWindowDrawList();
        const float radius = 34.0f * scale;
        const ImVec2 max(pos.x + size.x, pos.y + size.y);
        draw->AddRectFilled(pos, max, kPanelBorder, radius);
        const float inset = 7.0f * scale;
        const ImVec2 innerMin(pos.x + inset, pos.y + inset);
        const ImVec2 innerMax(max.x - inset, max.y - inset);
        // Rounded vertical gradient: a rounded fill in the bottom colour, then the
        // top colour faded over it through a multi-colour rect inside the rounding.
        draw->AddRectFilled(innerMin, innerMax, kPanelBottom, radius - inset);
        draw->AddRectFilledMultiColor(ImVec2(innerMin.x + radius * 0.3f, innerMin.y + inset),
                                      ImVec2(innerMax.x - radius * 0.3f, innerMin.y + (innerMax.y - innerMin.y) * 0.6f),
                                      kPanelTop, kPanelTop, IM_COL32(222, 242, 242, 0), IM_COL32(222, 242, 242, 0));
        draw->AddRect(innerMin, innerMax, kPanelInnerBorder, radius - inset, 0, 3.0f * scale);

        if (g_titleFont) ImGui::PushFont(g_titleFont);
        ImGui::SetWindowFontScale(scale);
        const char* title = g_page == Page::Controls ? Text("Controls", "Controles") : Text("Options", "Opciones");
        const float titleWidth = ImGui::CalcTextSize(title).x;
        const float headerWidth = titleWidth + 120.0f * scale;
        const ImVec2 headerMin(pos.x + (size.x - headerWidth) * 0.5f, pos.y + 26.0f * scale);
        const ImVec2 headerMax(headerMin.x + headerWidth, headerMin.y + ImGui::GetTextLineHeight() + 22.0f * scale);
        draw->AddRectFilled(headerMin, headerMax, IM_COL32(244, 252, 252, 255), 26.0f * scale);
        draw->AddRect(headerMin, headerMax, kPanelBorder, 26.0f * scale, 0, 3.0f * scale);
        draw->AddText(ImVec2(headerMin.x + (headerWidth - titleWidth) * 0.5f, headerMin.y + 11.0f * scale),
                      ImGui::GetColorU32(kNavy), title);
        if (g_titleFont) ImGui::PopFont();

        if (g_bodyFont) ImGui::PushFont(g_bodyFont);
        ImGui::SetWindowFontScale(scale);
        ImGui::SetCursorPosY(headerMax.y - pos.y + 34.0f * scale);

        if (g_page == Page::Controls) {
            DrawControlsPage(scale, size);
        } else {
            // Display mode.
            static constexpr std::array<const char*, 3> kModeConfig = {"windowed", "borderless", "exclusive"};
            const std::array<const char*, 3> modeNames = {
                Text("Window", "Ventana"),
                Text("Borderless fullscreen", "Pantalla completa (sin bordes)"),
                Text("Fullscreen", "Pantalla completa"),
            };
            int mode = std::clamp(static_cast<int>(aurora_get_display_mode()), 0, 2);
            if (const int d = ChoiceRow("display", Text("Display", "Pantalla"), modeNames[static_cast<size_t>(mode)], scale)) {
                const int next = (mode + d + 3) % 3;
                aurora_set_display_mode(static_cast<AuroraDisplayMode>(next));
                if (static_cast<int>(aurora_get_display_mode()) == next) {
                    RuntimeConfigFile::SetDisplayMode(kModeConfig[static_cast<size_t>(next)]);
                }
            }

            // Internal resolution (EFB scale).
            static constexpr std::array<float, 6> kScales = {1.0f, 2.0f, 3.0f, 4.0f, 6.0f, 8.0f};
            const std::array<const char*, 6> scaleNames = {
                Text("x1 (original Wii)", "x1 (Wii original)"), "x2 (1280x1056)", "x3 (1920x1584)", "x4 (2560x2112)",
                "x6 (3840x3168)", "x8 (5120x4224)",
            };
            const float current = settings_overlay::ResolutionScale();
            int scaleIndex = 0;
            for (size_t i = 0; i < kScales.size(); ++i) {
                if (std::fabs(kScales[i] - current) < 0.01f) scaleIndex = static_cast<int>(i);
            }
            if (const int d = ChoiceRow("scale", Text("Resolution quality", "Calidad de resolución"),
                                        scaleNames[static_cast<size_t>(scaleIndex)], scale)) {
                const int next = std::clamp(scaleIndex + d, 0, static_cast<int>(kScales.size()) - 1);
                settings_overlay::ApplyResolutionScale(kScales[static_cast<size_t>(next)]);
            }

            // Frame rate: native, the engine steps with the real frame time (castaway_engine.cpp).
            static constexpr std::array<uint32_t, 5> kRates = {0, 60, 100, 120, 144};
            const std::array<const char*, 5> rateNames = {
                Text("Original (50)", "Original (50)"),
                "60",
                "100",
                "120",
                "144",
            };
            const uint32_t rate = CastawayOptions_TargetFps();
            int rateIndex = 0;
            for (size_t i = 0; i < kRates.size(); ++i) {
                if (kRates[i] == rate) rateIndex = static_cast<int>(i);
            }
            if (const int d = ChoiceRow("rate", Text("Frames per second", "Fotogramas por segundo"),
                                        rateNames[static_cast<size_t>(rateIndex)], scale)) {
                const int next = std::clamp(rateIndex + d, 0, static_cast<int>(kRates.size()) - 1);
                SetTargetFps(kRates[static_cast<size_t>(next)]);
            }

            // Lighting model.
            if (ChoiceRow("ppl", Text("Lighting", "Iluminación"),
                          g_pplChoice ? Text("Per pixel", "Por píxel") : Text("Original", "Original"), scale)) {
                CastawayOptions_SetPerPixelLighting(!g_pplChoice);
            }

            // FPS counter.
            const bool showFps = settings_overlay::ShowFpsEnabled();
            if (ChoiceRow("fps", Text("Show FPS", "Mostrar FPS"), showFps ? Text("On", "Sí") : Text("Off", "No"), scale)) {
                settings_overlay::SetShowFpsEnabled(!showFps);
            }

            // Master volume in steps of 10%; 0 is silence (there is no separate mute).
            {
                const int volume = settings_overlay::AudioVolumePercent();
                const std::string label = std::to_string(volume) + "%";
                if (const int d = ChoiceRow("volume", Text("Volume", "Volumen"), label.c_str(), scale)) {
                    settings_overlay::SetAudioVolumePercent((volume / 10 + d) * 10);
                }
            }

            // Control scheme. PC: free mouse camera, no key on Nunchuk Z. Original: the game's own
            // camera and Nunchuk Z on the Z key. Switching puts that scheme's default keys back.
            {
                const bool original = RuntimeConfigFile::OriginalControls();
                if (ChoiceRow("scheme", Text("Controls", "Controles"),
                              original ? Text("Original", "Originales") : Text("PC", "PC"), scale)) {
                    KeyboardBindings::SetOriginalScheme(!original);
                    CastawayCamera::SetEnabled(original);  // PC turns the free camera back on
                }
            }

            // Mouse camera (right button + drag, wheel zoom) and its speed and vertical direction.
            const bool mouseCamera = CastawayCamera::Enabled();
            if (ChoiceRow("mousecam", Text("Mouse camera", "Cámara con mouse"),
                          mouseCamera ? Text("On", "Sí") : Text("Off", "No"), scale)) {
                CastawayCamera::SetEnabled(!mouseCamera);
            }
            const std::string speed = std::to_string(CastawayCamera::Speed());
            if (const int d = ChoiceRow("camspeed", Text("Camera speed", "Velocidad de cámara"), speed.c_str(), scale)) {
                CastawayCamera::SetSpeed(CastawayCamera::Speed() + d);
            }
            const bool invert = CastawayCamera::InvertY();
            if (ChoiceRow("caminvert", Text("Invert vertical", "Invertir vertical"),
                          invert ? Text("On", "Sí") : Text("Off", "No"), scale)) {
                CastawayCamera::SetInvertY(!invert);
            }

            // Keyboard keys.
            if (ChoiceRow("controls", Text("Keyboard", "Teclado"), Text("Change keys >", "Cambiar teclas >"), scale)) {
                g_page = Page::Controls;
            }

            // Done.
            const ImVec2 doneSize(260.0f * scale, 64.0f * scale);
            ImGui::SetCursorPos(ImVec2((size.x - doneSize.x) * 0.5f, size.y - doneSize.y - 40.0f * scale));
            ImGui::PushStyleColor(ImGuiCol_Button, kDone);
            ImGui::PushStyleColor(ImGuiCol_ButtonHovered, kDoneHover);
            ImGui::PushStyleColor(ImGuiCol_ButtonActive, kPillActive);
            if (ImGui::Button(Text("Done", "Listo"), doneSize)) {
                Close();
            }
            ImGui::PopStyleColor(3);
        }
        if (g_bodyFont) ImGui::PopFont();
    }
    ImGui::End();
    ImGui::PopStyleVar(2);
    ImGui::PopStyleColor(6);

    // B on the keyboard (Backspace or Escape) or the right mouse button goes back: from the
    // Controls page to the settings, from the settings out of the panel. Not while a key is being
    // captured.
    const bool captureEnded = std::exchange(g_captureEndedThisFrame, false);
    if (!g_capture.active && !captureEnded &&
        (ImGui::IsKeyPressed(ImGuiKey_Backspace, false) || ImGui::IsKeyPressed(ImGuiKey_Escape, false) ||
         ImGui::IsMouseClicked(ImGuiMouseButton_Right))) {
        if (g_page == Page::Controls) {
            g_page = Page::Settings;
        } else {
            Close();
        }
    }
}

// UTF-16BE string in guest memory, up to `maxChars`.
std::u16string ReadGuestWide(uint32_t address, size_t maxChars) {
    std::u16string text;
    for (size_t i = 0; i < maxChars; ++i) {
        const char16_t c = static_cast<char16_t>(Memory::Read16(address + static_cast<uint32_t>(i * 2)));
        if (c == 0) break;
        text.push_back(c);
    }
    return text;
}

void WriteGuestWide(uint32_t address, const std::u16string& text) {
    for (size_t i = 0; i < text.size(); ++i) {
        Memory::Write16(address + static_cast<uint32_t>(i * 2), static_cast<uint16_t>(text[i]));
    }
    Memory::Write16(address + static_cast<uint32_t>(text.size() * 2), 0);
}

// The localized "Credits" label and what replaces it. Every replacement is no
// longer than its original, so it fits the buffer the game allocated.
struct LabelSwap {
    std::u16string credits;
    std::u16string options;
    bool spanish;
};

const std::array<LabelSwap, 7>& LabelSwaps() {
    static const std::array<LabelSwap, 7> swaps = {{
        {u"Credits", u"Options", false},
        {u"Cr\u00e9ditos", u"Opciones", true},
        {u"Cr\u00e9dits", u"Options", false},
        {u"Mitwirkende", u"Optionen", false},
        {u"Riconoscimenti", u"Opzioni", false},
        {u"Crediti", u"Opzioni", false},
        {u"Aftiteling", u"Opties", false},
    }};
    return swaps;
}

} // namespace

extern "C" void CastawayOptions_OnImGuiInit(const AuroraWindowSize*) {
    ImGuiIO& io = ImGui::GetIO();
    io.Fonts->AddFontDefault();
    constexpr const char* kFont = "C:/Windows/Fonts/trebucbd.ttf";
    std::error_code error;
    if (std::filesystem::exists(kFont, error)) {
        g_titleFont = io.Fonts->AddFontFromFileTTF(kFont, 44.0f);
        g_bodyFont = io.Fonts->AddFontFromFileTTF(kFont, 30.0f);
    }
}

uint32_t CastawayOptions_TargetFps() noexcept {
    if (!g_targetFpsLoaded.exchange(true, std::memory_order_acq_rel)) {
        const uint32_t fps = ReadConfiguredFps();
        // Older builds stored interpolation targets (150/200); anything unknown falls back.
        const bool known = fps == 0 || fps == 60 || fps == 100 || fps == 120 || fps == 144;
        g_targetFps.store(known ? fps : kDefaultFps, std::memory_order_release);
    }
    return g_targetFps.load(std::memory_order_acquire);
}

namespace {
void SetTargetFps(uint32_t fps) {
    g_targetFps.store(fps, std::memory_order_release);
    g_targetFpsLoaded.store(true, std::memory_order_release);
    RuntimeConfigFile::WriteSetting("video", "castaway_fps", std::to_string(fps));
    VI_HLE_RefreshRetraceInterval();
}
} // namespace

bool CastawayOptions_PerPixelLightingAtStartup() noexcept {
    g_pplChoice = ReadConfiguredUint("castaway_ppl", 0) != 0;
    return g_pplChoice;
}

bool CastawayOptions_PerPixelLighting() noexcept { return g_pplChoice; }

void CastawayOptions_SetPerPixelLighting(bool enabled) noexcept {
    g_pplChoice = enabled;
    aurora_set_per_pixel_lighting(enabled);
    RuntimeConfigFile::WriteSetting("video", "castaway_ppl", enabled ? "1" : "0");
}

void CastawayOptions_SetTargetFps(uint32_t fps) noexcept { SetTargetFps(fps); }

bool CastawayOptions_IsOpen() noexcept { return g_open.load(std::memory_order_acquire); }

// Consumed once per KPAD read: true while input settles after closing.
bool CastawayOptions_TakeSettleFrame() noexcept {
    int frames = g_settleFrames.load(std::memory_order_acquire);
    while (frames > 0) {
        if (g_settleFrames.compare_exchange_weak(frames, frames - 1, std::memory_order_acq_rel)) {
            return true;
        }
    }
    return false;
}

void CastawayOptions_Draw() noexcept {
    if (g_open.load(std::memory_order_acquire)) {
        DrawPanel();
    }
}

extern "C" void func_801CFA90(CpuContext* ctx);  // MMUTarget::OnButtonSelect(const char*)
extern "C" void func_801CF868(CpuContext* ctx);  // MMUTarget::GetLocalizable
extern "C" void func_801CFC2C(CpuContext* ctx);  // MMUTarget::Update

namespace {
constexpr uint32_t kAptCallFunction = 0x8017BE34u;  // UIObjectBase::AptViewer_CallFunction
constexpr uint32_t kMmuShowString = 0x805D9B90u;    // "mmuShow"
constexpr uint32_t kMmuHideString = 0x805D9BA0u;    // "mmuHide"

void CallMenuFunction(CpuContext* ctx, uint32_t name) {
    CpuContext call = *ctx;
    call.gpr[3] = name;
    call.gpr[4] = 0;
    call.gpr[5] = 0;
    call.gpr[6] = 0;
    call.gpr[7] = 0;
    InvokeIndirectCpu(kAptCallFunction, &call);
}
} // namespace

// Main menu choice "1" is Credits: pause nothing, build no CRDTarget, just open
// the panel while the island menu keeps running behind it.
extern "C" void MMUTarget_OnButtonSelect_Castaway(CpuContext* ctx) {
    const uint32_t choice = ctx->gpr[4];
    try {
        if (choice != 0 && Memory::Read8(choice) == '1' && Memory::Read8(choice + 1) == 0) {
            CallMenuFunction(ctx, kMmuHideString);
            g_menuHidden.store(true, std::memory_order_release);
            g_open.store(true, std::memory_order_release);
            return;
        }
    } catch (const Memory::AccessViolation&) {
    }
    func_801CFA90(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x801CFA90, MMUTarget_OnButtonSelect_Castaway, "MMUTarget_OnButtonSelect_Castaway");

// Runs on the game thread every menu frame: bring the signposts back once the
// panel has closed.
extern "C" void MMUTarget_Update_Castaway(CpuContext* ctx) {
    if (!g_open.load(std::memory_order_acquire) && g_menuHidden.exchange(false, std::memory_order_acq_rel)) {
        CallMenuFunction(ctx, kMmuShowString);
    }
    func_801CFC2C(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x801CFC2C, MMUTarget_Update_Castaway, "MMUTarget_Update_Castaway");

extern "C" void MMUTarget_GetLocalizable_Castaway(CpuContext* ctx) {
    func_801CF868(ctx);
    const uint32_t label = ctx->gpr[3];
    if (label == 0) return;
    try {
        const std::u16string text = ReadGuestWide(label, 32);
        for (const auto& swap : LabelSwaps()) {
            if (text == swap.credits) {
                WriteGuestWide(label, swap.options);
                if (swap.spanish) g_spanish.store(true, std::memory_order_relaxed);
                break;
            }
        }
    } catch (const Memory::AccessViolation&) {
    }
}
REGISTER_NATIVE_FUNCTION_AS(0x801CF868, MMUTarget_GetLocalizable_Castaway, "MMUTarget_GetLocalizable_Castaway");

