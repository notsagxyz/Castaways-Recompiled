#pragma once

#include <aurora/aurora.h>
#include <aurora/event.h>

namespace settings_overlay {
// Apply persistent controller settings once Aurora has discovered host devices.
void InitializeRuntimeSettings() noexcept;
// Draw the F10 debug panel before each Aurora present.
void HandleEvents(const AuroraEvent* events) noexcept;
void Draw() noexcept;
void AdvancePresentedFrame() noexcept;
// Put host controllers back to a neutral state before the process ends.
void ReleaseControllers() noexcept;
// Shared with the Castaway in-game Options panel.
float ResolutionScale() noexcept;
void ApplyResolutionScale(float scale) noexcept;
bool ShowFpsEnabled() noexcept;
// Master volume, 0-100 (there is no mute: the Options panel can set 0).
int AudioVolumePercent() noexcept;
void SetAudioVolumePercent(int percent) noexcept;
void SetShowFpsEnabled(bool enabled) noexcept;
} // namespace settings_overlay
