#pragma once

// The mouse wheel in an object's action list (castaway_action_menu.cpp).
namespace CastawayActionMenu {
// True while the game is showing an action list that follows the Nunchuk tilt.
bool Open() noexcept;
// Wheel notches for the list (forward positive).
void AddWheel(float notches) noexcept;
} // namespace CastawayActionMenu
