#pragma once

#include <SDL3/SDL_scancode.h>

#include <array>
#include <cstddef>

// Keyboard keys for the emulated Wii Remote + Nunchuk and the PC camera, editable from the in-game
// Options panel and kept in Config.toml [keyboard] (keyboard_bindings.cpp).
namespace KeyboardBindings {
enum class Action : size_t {
    A, B, One, Two, Plus, Minus, Home,
    Up, Down, Left, Right,
    C, Z,
    StickUp, StickDown, StickLeft, StickRight,
    CameraLeft, CameraRight,
    Count
};
constexpr size_t kActionCount = static_cast<size_t>(Action::Count);
constexpr size_t kKeysPerAction = 2;

const char* Label(Action action, bool spanish) noexcept;
// Bound keys; SDL_SCANCODE_UNKNOWN marks an empty slot.
std::array<SDL_Scancode, kKeysPerAction> Keys(Action action) noexcept;
// True while any key bound to `action` is held in `keys` (SDL_GetKeyboardState).
bool Held(const bool* keys, Action action) noexcept;
// Binds `key` to slot `slot` (SDL_SCANCODE_UNKNOWN clears it) and saves it.
void SetKey(Action action, size_t slot, SDL_Scancode key) noexcept;
// Default keys of the current scheme (RuntimeConfigFile::OriginalControls).
void ResetToDefaults() noexcept;
// Switches the scheme and puts its default keys back.
void SetOriginalScheme(bool original) noexcept;
} // namespace KeyboardBindings
