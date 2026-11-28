#pragma once

#include <SDL3/SDL_events.h>

// Mouse and keyboard camera for The Sims 2: Castaway (castaway_camera.cpp).
namespace CastawayCamera {
// Host input for the camera; the overlay calls this only while game input is not blocked.
void HandleSdlEvent(const SDL_Event& event) noexcept;
// Ends a drag that is in progress (the overlay or a menu took the input).
void StopDragging() noexcept;
// True while the right button drags the camera: the emulated Wii pointer stays where it was.
bool IsDragging() noexcept;

// Options (Config.toml [controller] mouse_camera, camera_speed, camera_invert_y).
bool Enabled() noexcept;
void SetEnabled(bool enabled) noexcept;
int Speed() noexcept;  // 1-5
void SetSpeed(int speed) noexcept;
bool InvertY() noexcept;
void SetInvertY(bool invert) noexcept;
} // namespace CastawayCamera
