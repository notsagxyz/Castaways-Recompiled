// Keyboard keys for the emulated Wii Remote + Nunchuk and the PC camera.
//
// Each action has up to two keys, saved in Config.toml [keyboard] as SDL scancode names, e.g.
// `a = "Return,Space"`. An action missing from the file keeps its default keys. Two schemes: PC
// (default) leaves Nunchuk Z without a key, since it repeats the click; Original puts it on Z. The mouse is not
// configurable here: left button = A, back button = B, right button = camera.

#include "keyboard_bindings.h"

#include "runtime_config.h"

#include <SDL3/SDL_keyboard.h>

#include <mutex>
#include <string>

namespace KeyboardBindings {
namespace {
struct ActionInfo {
    const char* configKey;
    const char* english;
    const char* spanish;
    std::array<SDL_Scancode, kKeysPerAction> defaults;
};

constexpr std::array<ActionInfo, kActionCount> kActions = {{
    {"a", "A (select)", "A (seleccionar)", {SDL_SCANCODE_RETURN, SDL_SCANCODE_SPACE}},
    {"b", "B (back)", "B (volver)", {SDL_SCANCODE_ESCAPE, SDL_SCANCODE_BACKSPACE}},
    {"one", "1", "1", {SDL_SCANCODE_1, SDL_SCANCODE_UNKNOWN}},
    {"two", "2", "2", {SDL_SCANCODE_2, SDL_SCANCODE_UNKNOWN}},
    {"plus", "+", "+", {SDL_SCANCODE_EQUALS, SDL_SCANCODE_UNKNOWN}},
    {"minus", "-", "-", {SDL_SCANCODE_MINUS, SDL_SCANCODE_UNKNOWN}},
    {"home", "Home", "Home", {SDL_SCANCODE_H, SDL_SCANCODE_UNKNOWN}},
    {"up", "D-pad up", "Cruceta arriba", {SDL_SCANCODE_UP, SDL_SCANCODE_UNKNOWN}},
    {"down", "D-pad down", "Cruceta abajo", {SDL_SCANCODE_DOWN, SDL_SCANCODE_UNKNOWN}},
    {"left", "D-pad left", "Cruceta izquierda", {SDL_SCANCODE_LEFT, SDL_SCANCODE_UNKNOWN}},
    {"right", "D-pad right", "Cruceta derecha", {SDL_SCANCODE_RIGHT, SDL_SCANCODE_UNKNOWN}},
    {"c", "Nunchuk C", "Nunchuk C", {SDL_SCANCODE_C, SDL_SCANCODE_UNKNOWN}},
    {"z", "Nunchuk Z", "Nunchuk Z", {SDL_SCANCODE_UNKNOWN, SDL_SCANCODE_UNKNOWN}},
    {"stick_up", "Walk forward", "Caminar adelante", {SDL_SCANCODE_W, SDL_SCANCODE_UNKNOWN}},
    {"stick_down", "Walk back", "Caminar atrás", {SDL_SCANCODE_S, SDL_SCANCODE_UNKNOWN}},
    {"stick_left", "Walk left", "Caminar izquierda", {SDL_SCANCODE_A, SDL_SCANCODE_UNKNOWN}},
    {"stick_right", "Walk right", "Caminar derecha", {SDL_SCANCODE_D, SDL_SCANCODE_UNKNOWN}},
    {"camera_left", "Rotate camera left", "Girar cámara a la izquierda", {SDL_SCANCODE_Q, SDL_SCANCODE_UNKNOWN}},
    {"camera_right", "Rotate camera right", "Girar cámara a la derecha", {SDL_SCANCODE_E, SDL_SCANCODE_UNKNOWN}},
}};

// The default keys of an action in the current scheme.
std::array<SDL_Scancode, kKeysPerAction> Defaults(size_t action) {
    if (action == static_cast<size_t>(Action::Z) && RuntimeConfigFile::OriginalControls()) {
        return {SDL_SCANCODE_Z, SDL_SCANCODE_UNKNOWN};
    }
    return kActions[action].defaults;
}

std::mutex g_mutex;
bool g_loaded = false;
std::array<std::array<SDL_Scancode, kKeysPerAction>, kActionCount> g_keys{};

std::array<SDL_Scancode, kKeysPerAction> Parse(const std::string& text) {
    std::array<SDL_Scancode, kKeysPerAction> keys{};
    size_t slot = 0;
    size_t start = 0;
    while (slot < kKeysPerAction && start <= text.size()) {
        const size_t comma = text.find(',', start);
        const std::string name = text.substr(start, comma == std::string::npos ? std::string::npos : comma - start);
        if (!name.empty()) {
            keys[slot++] = SDL_GetScancodeFromName(name.c_str());
        }
        if (comma == std::string::npos) {
            break;
        }
        start = comma + 1;
    }
    return keys;
}

std::string Format(const std::array<SDL_Scancode, kKeysPerAction>& keys) {
    std::string text;
    for (SDL_Scancode key : keys) {
        if (key == SDL_SCANCODE_UNKNOWN) {
            continue;
        }
        if (!text.empty()) {
            text += ',';
        }
        text += SDL_GetScancodeName(key);
    }
    return text;
}

void LoadLocked() {
    if (g_loaded) {
        return;
    }
    for (size_t i = 0; i < kActionCount; ++i) {
        const auto saved = RuntimeConfigFile::KeyboardBinding(kActions[i].configKey);
        g_keys[i] = saved ? Parse(*saved) : Defaults(i);
    }
    g_loaded = true;
}
} // namespace

const char* Label(Action action, bool spanish) noexcept {
    const ActionInfo& info = kActions[static_cast<size_t>(action)];
    return spanish ? info.spanish : info.english;
}

std::array<SDL_Scancode, kKeysPerAction> Keys(Action action) noexcept {
    std::lock_guard lock(g_mutex);
    LoadLocked();
    return g_keys[static_cast<size_t>(action)];
}

bool Held(const bool* keys, Action action) noexcept {
    if (keys == nullptr) {
        return false;
    }
    for (SDL_Scancode key : Keys(action)) {
        if (key != SDL_SCANCODE_UNKNOWN && keys[key]) {
            return true;
        }
    }
    return false;
}

void SetKey(Action action, size_t slot, SDL_Scancode key) noexcept {
    if (slot >= kKeysPerAction) {
        return;
    }
    std::lock_guard lock(g_mutex);
    LoadLocked();
    auto& keys = g_keys[static_cast<size_t>(action)];
    keys[slot] = key;
    RuntimeConfigFile::SetKeyboardBinding(kActions[static_cast<size_t>(action)].configKey, Format(keys));
}

void ResetToDefaults() noexcept {
    std::lock_guard lock(g_mutex);
    LoadLocked();
    for (size_t i = 0; i < kActionCount; ++i) {
        g_keys[i] = Defaults(i);
        RuntimeConfigFile::SetKeyboardBinding(kActions[i].configKey, Format(g_keys[i]));
    }
}

void SetOriginalScheme(bool original) noexcept {
    RuntimeConfigFile::SetOriginalControls(original);
    ResetToDefaults();
}
} // namespace KeyboardBindings
