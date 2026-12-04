// Free mouse camera for The Sims 2: Castaway (PC only, switchable from Options).
//
// The game's camera, ESimsCam, works out every frame what it looks at (its target, normally the
// sim) and where its eye goes, then ESimsCam::SetWinPos (0x8020B69C) hands eye/target/up to the
// 3D window with E3DWindow::SetLookAt. Picking with the pointer, culling, the room under the
// camera and the sound listener all follow that window.
//
// The free camera orbits the game's own target with its own yaw, pitch and distance, like the
// free camera of PC ports such as Ship of Harkinian. SetWinPos is wrapped: the game's camera runs
// as usual (so it keeps following the sim and knows about rooms and terrain), then the view is
// replaced with the orbit. The game's camera rotation is kept equal to the orbit's yaw, so the
// sim walks relative to what is on screen.
//  - Right button held: the cursor is captured; horizontal motion turns around the sim, vertical
//    motion raises or lowers the camera, from just above the ground to almost straight down.
//  - Mouse wheel: closer / farther.
//  - Q / E (rebindable): turn at the game's own camera rotation speed (90 degrees per second).
//  - Middle button: give the camera back to the game until the next camera input.
// Any of the first three takes the camera. Cutscenes (the CameraDirector in control) and the
// camera modes attached to an object keep the game's view while they last.
// Addresses and offsets are from the decompilation.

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
#include <cstdlib>
#include <mutex>

bool CastawayOptions_IsOpen() noexcept;

extern "C" void func_8020B69C(CpuContext* ctx);  // ESimsCam::SetWinPos(E3DWindow&)
extern "C" void func_80283F78(CpuContext* ctx);  // E3DWindow::SetLookAt(eye, target, up)

namespace {
// ESimsCam fields. +0x700 holds the parameters the camera eases towards, +0x720 the ones in use:
// target (EVec3), zoom (+0xC), rotation (+0x10, degrees about the vertical Z axis), tilt (+0x14).
constexpr uint32_t kCamParams = 0x004;        // SimsCameraParameters*
constexpr uint32_t kCamEye = 0x664;           // EVec3
constexpr uint32_t kCamUp = 0x670;            // EVec3
constexpr uint32_t kCamGoalRotation = 0x710;  // float
constexpr uint32_t kCamTarget = 0x720;        // EVec3, the target in use
constexpr uint32_t kCamRotation = 0x730;      // float, the rotation in use
constexpr uint32_t kCamFollowMode = 0x73C;    // 0 and 1 follow a target; 2-4 sit on an object
// SimsCameraParameters: a second set of values is used when +0x19C is 1.
constexpr uint32_t kParamsVariant = 0x19C;
constexpr uint32_t kMinZoom[2] = {0x24, 0x44};
constexpr uint32_t kMaxZoom[2] = {0x28, 0x48};
constexpr uint32_t kLookatHeight[2] = {0x9C, 0xA0};
// The direction the eye sits in at rotation 0 is -(+0xCC - +0xC0), flattened (CalcEyePosition).
constexpr uint32_t kParamsBaseFrom = 0xC0;
constexpr uint32_t kParamsBaseTo = 0xCC;
// _globals+0x1D0 is the CameraDirector; it runs the camera unless its state (+0x2AC) is 0 or 8.
constexpr uint32_t kCameraDirectorPtr = 0x8049B6C0 + 0x1D0;
constexpr uint32_t kDirectorState = 0x2AC;

constexpr float kPi = 3.14159265358979f;
constexpr float kKeyRotationDegreesPerSecond = 90.0f;  // ReadControllerRotation's +-90
constexpr float kWheelStep = 0.88f;                    // distance factor per wheel notch, forward
constexpr float kMaxPitch = 85.0f;                     // degrees above the horizontal
// Below the horizontal the eye may go down to this fraction of the look-at height under the
// target, which keeps it above the sim's feet.
constexpr float kLowestEyeFraction = 0.6f;
// Degrees per mouse pixel for camera speeds 1-5.
constexpr std::array<float, 5> kDegreesPerPixel = {0.06f, 0.10f, 0.15f, 0.22f, 0.32f};

std::atomic<bool> g_enabled{RuntimeConfigFile::MouseCamera(true)};
std::atomic<int> g_speed{RuntimeConfigFile::CameraSpeed(3)};
std::atomic<bool> g_invertY{RuntimeConfigFile::CameraInvertY(false)};
std::atomic<bool> g_dragging{false};
SDL_WindowID g_dragWindow = 0;
// Where the cursor was when the drag started: it goes back there when the drag ends. Relative mode
// hides the cursor but Windows still moves it, so without this it jumped on release.
float g_dragStartX = 0.0f;
float g_dragStartY = 0.0f;

// Input gathered from SDL events until the game thread takes it.
struct Pending {
    float x = 0.0f, y = 0.0f, wheel = 0.0f;
    bool reset = false;
};
std::mutex g_pendingMutex;
Pending g_pending;

// The orbit (game thread only).
struct Orbit {
    bool active = false;
    uint32_t camera = 0;
    float yaw = 0.0f;       // degrees, in the game's rotation units
    float pitch = 0.0f;     // degrees above the horizontal
    float distance = 0.0f;
};
Orbit g_orbit;

struct Vec3 {
    float x, y, z;
};

Vec3 ReadVec(uint32_t address) {
    return {Memory::ReadFloat32(address), Memory::ReadFloat32(address + 4), Memory::ReadFloat32(address + 8)};
}

void WriteVec(uint32_t address, const Vec3& v) {
    Memory::WriteFloat32(address, v.x);
    Memory::WriteFloat32(address + 4, v.y);
    Memory::WriteFloat32(address + 8, v.z);
}

float WrapDegrees(float degrees) {
    degrees = std::fmod(degrees, 360.0f);
    return degrees < 0.0f ? degrees + 360.0f : degrees;
}

// CASTAWAY_CAMERA_TEST=1 drives the camera by itself (for tests that must not use the mouse):
// after a few seconds of play it circles the sim, sweeps the height up and down and zooms.
Pending TestInput() {
    static const bool enabled = [] {
        const char* value = std::getenv("CASTAWAY_CAMERA_TEST");
        return value != nullptr && value[0] == '1';
    }();
    static int frame = 0;
    if (!enabled || ++frame < 600) {
        return {};
    }
    const int t = frame - 600;
    Pending input;
    input.x = 4.0f;
    input.y = (t / 240) % 2 == 0 ? -3.0f : 3.0f;
    input.wheel = (t % 120) == 0 ? ((t / 480) % 2 == 0 ? 1.0f : -1.0f) : 0.0f;
    return input;
}

Pending TakePending() {
    std::lock_guard lock(g_pendingMutex);
    Pending taken = g_pending;
    g_pending = {};
    const Pending test = TestInput();
    taken.x += test.x;
    taken.y += test.y;
    taken.wheel += test.wheel;
    return taken;
}

// Host seconds since the previous frame, for the Q/E keys.
float FrameSeconds() {
    using Clock = std::chrono::steady_clock;
    static Clock::time_point last = Clock::now();
    const Clock::time_point now = Clock::now();
    const float seconds = std::chrono::duration<float>(now - last).count();
    last = now;
    return std::clamp(seconds, 0.0f, 0.1f);
}

// Q/E rotation for this frame, in degrees.
float KeyRotation(float seconds) {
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

size_t ParamsSet(uint32_t params) { return Memory::Read32(params + kParamsVariant) == 1 ? 1 : 0; }

bool DirectorInControl() {
    const uint32_t director = Memory::Read32(kCameraDirectorPtr);
    if (director == 0) {
        return false;
    }
    const uint32_t state = Memory::Read32(director + kDirectorState);
    return state != 0 && state != 8;
}

// Starts the orbit from where the game's camera is now.
void TakeCamera(uint32_t camera) {
    const Vec3 eye = ReadVec(camera + kCamEye);
    const Vec3 target = ReadVec(camera + kCamTarget);
    const Vec3 d{eye.x - target.x, eye.y - target.y, eye.z - target.z};
    const float distance = std::sqrt(d.x * d.x + d.y * d.y + d.z * d.z);
    g_orbit.active = true;
    g_orbit.camera = camera;
    g_orbit.yaw = WrapDegrees(Memory::ReadFloat32(camera + kCamRotation));
    g_orbit.pitch = distance > 0.0f ? std::asin(std::clamp(d.z / distance, -1.0f, 1.0f)) * 180.0f / kPi : 45.0f;
    g_orbit.distance = distance > 0.0f ? distance : 10.0f;
}

// Calls E3DWindow::SetLookAt with the three vectors on the guest stack.
void SetLookAt(CpuContext* ctx, uint32_t window, const Vec3& eye, const Vec3& target, const Vec3& up) {
    const uint32_t savedSp = ctx->gpr[1];
    const uint32_t sp = (savedSp - 0x60) & ~0xFu;
    Memory::Write32(sp, savedSp);  // back chain
    WriteVec(sp + 0x10, eye);
    WriteVec(sp + 0x20, target);
    WriteVec(sp + 0x30, up);
    ctx->gpr[1] = sp;
    ctx->gpr[3] = window;
    ctx->gpr[4] = sp + 0x10;
    ctx->gpr[5] = sp + 0x20;
    ctx->gpr[6] = sp + 0x30;
    func_80283F78(ctx);
    ctx->gpr[1] = savedSp;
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
            g_dragStartX = event.button.x;
            g_dragStartY = event.button.y;
            if (SDL_Window* window = SDL_GetWindowFromID(g_dragWindow)) {
                SDL_SetWindowRelativeMouseMode(window, true);
            }
            g_dragging.store(true);
        } else if (event.button.button == SDL_BUTTON_MIDDLE) {
            std::lock_guard lock(g_pendingMutex);
            g_pending.reset = true;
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
            g_pending.x += event.motion.xrel;
            g_pending.y += event.motion.yrel;
        }
        break;
    case SDL_EVENT_MOUSE_WHEEL: {
        const float notches = event.wheel.direction == SDL_MOUSEWHEEL_FLIPPED ? -event.wheel.y : event.wheel.y;
        std::lock_guard lock(g_pendingMutex);
        g_pending.wheel += notches;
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
        SDL_WarpMouseInWindow(window, g_dragStartX, g_dragStartY);
    }
}

bool IsDragging() noexcept { return g_dragging.load(std::memory_order_relaxed); }

bool Enabled() noexcept { return g_enabled.load(); }
void SetEnabled(bool enabled) noexcept {
    g_enabled.store(enabled);
    if (!enabled) {
        StopDragging();
        std::lock_guard lock(g_pendingMutex);
        g_pending = {};
        g_pending.reset = true;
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

// ESimsCam::SetWinPos (0x8020B69C): the game's view, then the orbit in its place.
extern "C" void ESimsCam_SetWinPos_Castaway(CpuContext* ctx)
{
    const uint32_t camera = ctx->gpr[3];
    const uint32_t window = ctx->gpr[4];
    const float seconds = FrameSeconds();
    const Pending input = TakePending();

    if (input.reset || g_orbit.camera != camera || !g_enabled.load(std::memory_order_relaxed)) {
        g_orbit.active = false;  // a new camera (another area) starts with the game's view
    }
    const bool gameView = DirectorInControl() || Memory::Read32(camera + kCamFollowMode) > 1;
    const float keys = gameView ? 0.0f : KeyRotation(seconds);
    const bool wheel = input.wheel != 0.0f && !CastawayOptions_IsOpen();
    if (!g_orbit.active && !gameView && g_enabled.load(std::memory_order_relaxed) &&
        (input.x != 0.0f || input.y != 0.0f || wheel || keys != 0.0f)) {
        TakeCamera(camera);
    }
    if (!g_orbit.active || gameView) {
        func_8020B69C(ctx);
        return;
    }

    // Only the player turns the orbit: the game's own turns (it swings the camera behind the sim
    // while walking sideways) are overwritten below.
    // Dragging right turns the view to the right (the orbit goes the other way round).
    g_orbit.yaw = WrapDegrees(g_orbit.yaw - input.x * DegreesPerPixel() + keys);
    // Like mouse look: moving the mouse up looks up (the camera goes down), down looks down;
    // "invert" flips it.
    const float ySign = g_invertY.load() ? -1.0f : 1.0f;
    g_orbit.pitch += ySign * input.y * DegreesPerPixel();
    const uint32_t params = Memory::Read32(camera + kCamParams);
    const size_t set = ParamsSet(params);
    const float minZoom = Memory::ReadFloat32(params + kMinZoom[set]);
    const float maxZoom = Memory::ReadFloat32(params + kMaxZoom[set]);
    if (wheel) {
        g_orbit.distance *= std::pow(kWheelStep, input.wheel);
    }
    g_orbit.distance = std::clamp(g_orbit.distance, std::max(0.5f * minZoom, 0.5f), std::max(1.25f * maxZoom, 1.0f));
    const float lookatHeight = std::max(Memory::ReadFloat32(params + kLookatHeight[set]), 0.0f);
    const float lowest = -std::asin(std::min(kLowestEyeFraction * lookatHeight / g_orbit.distance, 1.0f)) * 180.0f / kPi;
    g_orbit.pitch = std::clamp(g_orbit.pitch, lowest, kMaxPitch);

    // The game works out its camera with the orbit's rotation, so its target and everything that
    // depends on the rotation match the view.
    Memory::WriteFloat32(camera + kCamGoalRotation, g_orbit.yaw);
    Memory::WriteFloat32(camera + kCamRotation, g_orbit.yaw);
    const uint32_t savedSp = ctx->gpr[1];
    func_8020B69C(ctx);
    ctx->gpr[1] = savedSp;

    // Where the eye sits at this rotation (CalcEyePosition: the flattened base direction turned
    // about Z), then the orbit's pitch and distance.
    const Vec3 from = ReadVec(params + kParamsBaseFrom);
    const Vec3 to = ReadVec(params + kParamsBaseTo);
    const float azimuth = std::atan2(-(to.y - from.y), -(to.x - from.x)) + g_orbit.yaw * kPi / 180.0f;
    const float pitch = g_orbit.pitch * kPi / 180.0f;
    const Vec3 target = ReadVec(camera + kCamTarget);
    const float horizontal = g_orbit.distance * std::cos(pitch);
    const Vec3 eye{target.x + horizontal * std::cos(azimuth), target.y + horizontal * std::sin(azimuth),
                   target.z + g_orbit.distance * std::sin(pitch)};
    WriteVec(camera + kCamEye, eye);
    SetLookAt(ctx, window, eye, target, ReadVec(camera + kCamUp));
}
REGISTER_NATIVE_FUNCTION_AS(0x8020B69C, ESimsCam_SetWinPos_Castaway, "ESimsCam_SetWinPos_Castaway");
