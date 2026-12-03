#pragma once

#include <dolphin/gx/GXStruct.h>

#include <cstdint>

// Keyboard and mouse pictures in place of the Wii button icons that tutorials and hints draw
// inline with their text (castaway_button_icons.cpp).
namespace CastawayButtonIcons {
// Options toggle, saved as [controller] pc_button_icons. On by default.
bool Enabled() noexcept;
void SetEnabled(bool enabled) noexcept;

// GX hooks, on the game thread with the GX texture lock held. TexObjInitialized marks that a
// texture may have become a button icon; Replacement returns the picture to bind in place of
// guest texture object `texObj` (image at `dataAddr`, `width` x `height`), or null to keep it.
void TexObjInitialized() noexcept;
GXTexObj* Replacement(uint32_t texObj, uint32_t dataAddr, uint16_t width, uint16_t height) noexcept;
} // namespace CastawayButtonIcons
