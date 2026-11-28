// Mouse and keyboard camera for The Sims 2: Castaway (PC only, switchable from Options).
//
// The game's camera, ESimsCam, keeps target rotation (+0x710, degrees), zoom (+0x70C) and tilt
// (+0x714). While the player has the camera (not in cutscenes, the intro or social mode),
// ESimsCam::Update calls HandleRotation and HandleZoom every frame and then eases the real camera
// towards those targets with its own smoothing, limits and terrain checks. Both handlers are
// wrapped here: the game's own handling runs first, then the PC input is added to the same targets.
//  - Right button held: the cursor is captured; horizontal motion rotates, vertical motion tilts.
//    The game derives the tilt from the zoom on every zoom change, so the vertical drag is kept as
//    an offset on top of that tilt, within the game's tilt range.
//  - Mouse wheel: zoom through the game's ApplyZoom, which also keeps the zoom-derived tilt.
//  - Q / E (rebindable): rotate at the game's own camera rotation speed (90 degrees per second).
// Outside those two handlers nothing changes, so the camera stays the game's whenever the game
// does not hand it to the player. Addresses and offsets are from the decompilation.

#include "castaway_camera.h"

#include "abi_bridge.h"
#include "keyboard_bindings.h"
#include "memory.h"
#include "runtime_config.h"

#include <SDL3/SDL_keyboard.h>
#include <SDL3/SDL_mouse.h>
#include <SDL3/SDL_video.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <mutex>

bool CastawayOptions_IsOpen() noexcept;

extern "C" void func_80207D70(CpuContext* ctx);  // ESimsCam::HandleRotation()
extern "C" void func_8020807C(CpuContext* ctx);  // ESimsCam::HandleZoom()
extern "C" void func_80207AC8(CpuContext* ctx);  // ESimsCam::ApplyZoom(float)

namespace {
// ESimsCam fields.
constexpr uint32_t kCamParams = 0x004;    // SimsCameraParameters*
constexpr uint32_t kCamMode = 0x6F8;      // CameraMode; mode 3 keeps a fixed tilt
constexpr uint32_t kCamZoom = 0x70C;
constexpr uint32_t kCamRotation = 0x710;
constexpr uint32_t kCamTilt = 0x714;
// SimsCameraParameters: a second set of limits is used when +0x19C is 1.
constexpr uint32_t kParamsVariant = 0x19C;
constexpr uint32_t kMinZoom[2] = {0x24, 0x44};
constexpr uint32_t kMaxZoom[2] = {0x28, 0x48};
constexpr uint32_t kMinTilt[2] = {0x4C, 0x54};
constexpr uint32_t kMaxTilt[2] = {0x50, 0x58};
constexpr uint32_t kCameraModeFixedTilt = 3;

constexpr float kKeyRotationDegreesPerSecond = 90.0f;  // ReadControllerRotation's +-90
constexpr float kWheelZoomFraction = 0.08f;            // of the zoom range, per wheel notch
// Degrees per mouse pixel for camera speeds 1-5.
constexpr std::array<float, 5> kDegreesPerPixel = {0.06f, 0.10f, 0.15f, 0.22f, 0.32f};

std::atomic<bool> g_enabled{RuntimeConfigFile::MouseCamera(true)};
std::atomic<int> g_speed{RuntimeConfigFile::CameraSpeed(3)};
std::atomic<bool> g_invertY{RuntimeConfigFile::CameraInvertY(false)};
std::atomic<bool> g_dragging{false};
SDL_WindowID g_dragWindow = 0;

// Input gathered from SDL events until the camera handlers take it.
std::mutex g_pendingMutex;
float g_pendingX = 0.0f;
float g_pendingY = 0.0f;
float g_pendingWheel = 0.0f;

// Vertical drag, as degrees on top of the tilt the game derives from the zoom (game thread).
float g_tiltOffset = 0.0f;

struct Limits {
    float minZoom, maxZoom, minTilt, maxTilt;
};

Limits ReadLimits(uint32_t camera) {
    const uint32_t params = Memory::Read32(camera + kCamParams);
    const size_t set = Memory::Read32(params + kParamsVariant) == 1 ? 1 : 0;
    return {Memory::ReadFloat32(params + kMinZoom[set]), Memory::ReadFloat32(params + kMaxZoom[set]),
            Memory::ReadFloat32(params + kMinTilt[set]), Memory::ReadFloat32(params + kMaxTilt[set])};
}

// Takes (and clears) one of the pending inputs.
float Take(float& pending) {
    std::lock_guard lock(g_pendingMutex);
    const float value = pending;
    pending = 0.0f;
    return value;
}

// Host seconds since the previous rotation update, for the Q/E keys.
float FrameSeconds() {
    using Clock = std::chrono::steady_clock;
    static Clock::time_point last = Clock::now();
    const Clock::time_point now = Clock::now();
    const float seconds = std::chrono::duration<float>(now - last).count();
    last = now;
    return std::clamp(seconds, 0.0f, 0.1f);
}

// Q/E rotation for this frame, in degrees.
float KeyRotation() {
    const float seconds = FrameSeconds();
    if (CastawayOptions_IsOpen()) {
        return 0.0f;
    }
    const bool* keys = SDL_GetKeyboardState(nullptr);
    if (keys == nullptr) {
        return 0.0f;
    }
    using KeyboardBindings::Action;
    return ((KeyboardBindings::Held(keys, Action::CameraRight) ? 1.0f : 0.0f) -
            (KeyboardBindings::Held(keys, Action::CameraLeft) ? 1.0f : 0.0f)) *
           kKeyRotationDegreesPerSecond * seconds;
}

float DegreesPerPixel() {
    return kDegreesPerPixel[static_cast<size_t>(std::clamp(g_speed.load(), 1, 5) - 1)];
}
} // namespace

namespace CastawayCamera {
void HandleSdlEvent(const SDL_Event& event) noexcept {
    if (!g_enabled.load(std::memory_order_relaxed)) {
        return;
    }
    switch (event.type) {
    case SDL_EVENT_MOUSE_BUTTON_DOWN:
        if (event.button.button == SDL_BUTTON_RIGHT && !g_dragging.load()) {
            g_dragWindow = event.button.windowID;
            if (SDL_Window* window = SDL_GetWindowFromID(g_dragWindow)) {
                SDL_SetWindowRelativeMouseMode(window, true);
            }
            g_dragging.store(true);
        }
        break;
    case SDL_EVENT_MOUSE_BUTTON_UP:
        if (event.button.button == SDL_BUTTON_RIGHT) {
            StopDragging();
        }
        break;
    case SDL_EVENT_MOUSE_MOTION:
        if (g_dragging.load()) {
            std::lock_guard lock(g_pendingMutex);
            g_pendingX += event.motion.xrel;
            g_pendingY += event.motion.yrel;
        }
        break;
    case SDL_EVENT_MOUSE_WHEEL: {
        const float notches = event.wheel.direction == SDL_MOUSEWHEEL_FLIPPED ? -event.wheel.y : event.wheel.y;
        std::lock_guard lock(g_pendingMutex);
        g_pendingWheel += notches;
        break;
    }
    case SDL_EVENT_WINDOW_FOCUS_LOST:
        StopDragging();
        break;
    default:
        break;
    }
}

void StopDragging() noexcept {
    if (!g_dragging.exchange(false)) {
        return;
    }
    if (SDL_Window* window = SDL_GetWindowFromID(g_dragWindow)) {
        SDL_SetWindowRelativeMouseMode(window, false);
    }
}

bool IsDragging() noexcept { return g_dragging.load(std::memory_order_relaxed); }

bool Enabled() noexcept { return g_enabled.load(); }
void SetEnabled(bool enabled) noexcept {
    g_enabled.store(enabled);
    if (!enabled) {
        StopDragging();
        g_tiltOffset = 0.0f;
    }
    RuntimeConfigFile::SetMouseCamera(enabled);
}
int Speed() noexcept { return g_speed.load(); }
void SetSpeed(int speed) noexcept {
    g_speed.store(std::clamp(speed, 1, 5));
    RuntimeConfigFile::SetCameraSpeed(g_speed.load());
}
bool InvertY() noexcept { return g_invertY.load(); }
void SetInvertY(bool invert) noexcept {
    g_invertY.store(invert);
    RuntimeConfigFile::SetCameraInvertY(invert);
}
} // namespace CastawayCamera

// ESimsCam::HandleRotation (0x80207D70): the game's rotation, then the mouse drag and Q/E.
// Returns whether the camera rotated, as the original does.
extern "C" void ESimsCam_HandleRotation_Castaway(CpuContext* ctx)
{
    const uint32_t camera = ctx->gpr[3];
    func_80207D70(ctx);
    if (!g_enabled.load(std::memory_order_relaxed)) {
        return;
    }
    const float degrees = Take(g_pendingX) * DegreesPerPixel() + KeyRotation();
    if (degrees == 0.0f) {
        return;
    }
    float rotation = std::fmod(Memory::ReadFloat32(camera + kCamRotation) + degrees, 360.0f);
    if (rotation < 0.0f) {
        rotation += 360.0f;
    }
    Memory::WriteFloat32(camera + kCamRotation, rotation);
    ctx->gpr[3] = 1;
}
REGISTER_NATIVE_FUNCTION_AS(0x80207D70, ESimsCam_HandleRotation_Castaway, "ESimsCam_HandleRotation_Castaway");

// ESimsCam::HandleZoom (0x8020807C): the game's zoom, then the wheel and the vertical drag.
// Returns whether the camera zoomed, as the original does.
extern "C" void ESimsCam_HandleZoom_Castaway(CpuContext* ctx)
{
    const uint32_t camera = ctx->gpr[3];
    func_8020807C(ctx);
    if (!g_enabled.load(std::memory_order_relaxed)) {
        return;
    }
    const float y = Take(g_pendingY);
    const float wheel = Take(g_pendingWheel);
    const Limits limits = ReadLimits(camera);
    bool moved = ctx->gpr[3] != 0;
    if (wheel != 0.0f && !CastawayOptions_IsOpen()) {
        // ApplyZoom subtracts its argument from the zoom distance: wheel forward moves in.
        ctx->gpr[3] = camera;
        ctx->fpr[1].d = wheel * kWheelZoomFraction * (limits.maxZoom - limits.minZoom);
        func_80207AC8(ctx);
        moved = true;
    }
    if (Memory::Read32(camera + kCamMode) != kCameraModeFixedTilt) {
        const float tiltRange = limits.maxTilt - limits.minTilt;
        if (y != 0.0f) {
            // Moving the mouse up lowers the tilt value; "invert" flips it.
            const float sign = g_invertY.load() ? -1.0f : 1.0f;
            g_tiltOffset = std::clamp(g_tiltOffset + sign * y * DegreesPerPixel(), -std::fabs(tiltRange),
                                      std::fabs(tiltRange));
        }
        if (g_tiltOffset != 0.0f && limits.maxZoom > limits.minZoom) {
            // The tilt ApplyZoom derives from the zoom (CalcTiltFromZoom), plus the drag offset.
            const float zoom = Memory::ReadFloat32(camera + kCamZoom);
            const float derived =
                limits.minTilt + (zoom - limits.minZoom) / (limits.maxZoom - limits.minZoom) * tiltRange;
            const float lo = std::min(limits.minTilt, limits.maxTilt);
            const float hi = std::max(limits.minTilt, limits.maxTilt);
            Memory::WriteFloat32(camera + kCamTilt, std::clamp(derived + g_tiltOffset, lo, hi));
            moved = true;
        }
    }
    ctx->gpr[3] = moved ? 1 : 0;
}
REGISTER_NATIVE_FUNCTION_AS(0x8020807C, ESimsCam_HandleZoom_Castaway, "ESimsCam_HandleZoom_Castaway");
