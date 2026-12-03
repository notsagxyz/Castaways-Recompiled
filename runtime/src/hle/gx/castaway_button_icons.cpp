// Keyboard and mouse pictures in place of the Wii button icons.
//
// Tutorial and hint text marks buttons as <BUTTON_xx>; AptParagraph::Build turns each into an
// AptShaderWord that draws UIButtonImages::GetButtonShader(xx), a shader from shaders.arc
// ("button_wii_A", "button_wii_dpad", ...). GetButtonShader caches the shader per index in the
// UIButtonImages instance, so the GX texture object behind every cached button shader can be
// found by following the engine's own pointers (ERShader -> EShader -> ETexture ->
// ENgcTextureBase). When GXLoadTexObj binds one of those, a picture drawn here is bound instead:
// a keycap with the key the Options panel binds to that Wii button, or the mouse for A (and for Z
// while Z has no key, since the click does the same thing). The pictures are redrawn when the
// keys change. The HUD icons that share the table (pause, tools, inventory...) are left alone.

#include "castaway_button_icons.h"

#include "castaway_camera.h"
#include "keyboard_bindings.h"
#include "memory.h"
#include "runtime_config.h"
#include "runtime_log.h"

#include <dolphin/gx/GXEnum.h>
#include <dolphin/gx/GXTexture.h>

#include <SDL3/SDL_keyboard.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <deque>
#include <map>
#include <memory>
#include <string>
#include <vector>

#define STB_TRUETYPE_IMPLEMENTATION
#define STBTT_STATIC
#include "imstb_truetype.h"

namespace CastawayButtonIcons {
namespace {

// ---------------------------------------------------------------------------------------------
// Guest layout (The Sims 2: Castaway, R42P69)
// ---------------------------------------------------------------------------------------------
constexpr uint32_t kButtonImagesInstance = 0x805DBA98u;  // UIButtonImages::instance
constexpr uint32_t kShaderCacheOffset = 0x90u;           // ERShader* per button index
constexpr uint32_t kButtonCount = 0x23u;
constexpr uint32_t kERShaderShader = 0x14u;              // ERShader::GetShader: EShader*,
constexpr uint32_t kERShaderParent = 0x18u;              //   else the parent ERShader's
constexpr uint32_t kEShaderFlags = 0x08u;                // EShader::GetTexture
constexpr uint32_t kEShaderMultiFlag = 0x04000000u;
constexpr uint32_t kEShaderTextures = 0x30u;
constexpr uint32_t kEShaderMultiIndex = 0x44u;
constexpr uint32_t kNgcTextureBase = 0x28u;              // ENgcTexture -> ENgcTextureBase
constexpr uint32_t kTextureBaseTexObj = 0x48u;           // GXTexObj passed to GXLoadTexObj
constexpr uint32_t kTextureBaseImage = 0x74u;            // image data passed to GXInitTexObj

// What each button index shows, from UIButtonImages::DefineIDs (CRC32 of the upper-case shader
// name): index 0x00 is "button_wii_Z", 0x09 "button_wii_Banalog" (B + stick), and so on.
enum class Part : uint8_t {
    None, A, B, C, Z, One, Two, Minus, Stick, Dpad, Up, Down, Left, Right,
    LookAround, LookLeft, LookRight, ZoomIn, ZoomOut,  // camera tips: D-pad on the Wii
};
struct Icon {
    Part first = Part::None;
    Part second = Part::None;
};
constexpr std::array<Icon, kButtonCount> kIcons = {{
    {Part::Z},                 // 0x00
    {Part::B},                 // 0x01
    {Part::Stick},             // 0x02
    {Part::Dpad},              // 0x03
    {Part::LookAround},        // 0x04 "Look around using ..."
    {Part::One},               // 0x05
    {Part::C},                 // 0x06
    {Part::One},               // 0x07
    {Part::Two},               // 0x08
    {Part::B, Part::Stick},    // 0x09
    {Part::Down},              // 0x0A
    {Part::C, Part::Minus},    // 0x0B
    {Part::C},                 // 0x0C
    {Part::Two},               // 0x0D
    {Part::C, Part::A},        // 0x0E
    {Part::Up},                // 0x0F
    {Part::Z, Part::Dpad},     // 0x10
    {Part::Stick},             // 0x11
    {Part::Left},              // 0x12
    {Part::B},                 // 0x13
    {Part::Right},             // 0x14
    {Part::Left},              // 0x15
    {Part::Right},             // 0x16
    {Part::LookLeft},          // 0x17 "Look left and right with ... and ..."
    {Part::LookRight},         // 0x18
    {Part::ZoomIn},            // 0x19 "Zoom in and out with ... and ..."
    {Part::ZoomOut},           // 0x1A
    {Part::A},                 // 0x1B
    {}, {}, {}, {}, {}, {},    // 0x1C-0x21: HUD icons (pause, tools, inventory, ...), not buttons
    {Part::C},                 // 0x22
}};

std::atomic<int> g_enabled{-1};  // -1 = not read from Config.toml yet

// ---------------------------------------------------------------------------------------------
// Which guest texture objects are button icons
// ---------------------------------------------------------------------------------------------
struct Known {
    uint32_t texObj = 0;
    uint32_t image = 0;  // physical
    uint8_t button = 0;
};
std::vector<Known> g_known;
bool g_rescan = true;
uint32_t g_callsSinceScan = 0;
constexpr uint32_t kRescanEveryCalls = 4096;

uint32_t Physical(uint32_t address) {
    return address & 0x1FFFFFFFu;
}

bool ReadByte(uint32_t address, uint8_t& value) {
    uint32_t word = 0;
    if (!Memory::TryRead32(address & ~3u, word)) return false;
    value = static_cast<uint8_t>(word >> (24u - 8u * (address & 3u)));
    return true;
}

bool ReadPointer(uint32_t address, uint32_t& value) {
    if (!Memory::TryRead32(address, value) || value == 0) {
        return false;
    }
    return (value & 0xF0000000u) == 0x80000000u || (value & 0xF0000000u) == 0x90000000u;
}

// The ETexture an ERShader samples first, as ENgcShader::Select picks it.
bool ShaderTexture(uint32_t erShader, uint32_t& texture) {
    uint32_t shader = 0;
    if (!ReadPointer(erShader + kERShaderShader, shader)) {
        uint32_t parent = 0;
        if (!ReadPointer(erShader + kERShaderParent, parent) || !ReadPointer(parent + kERShaderShader, shader)) {
            return false;
        }
    }
    uint32_t flags = 0;
    if (!Memory::TryRead32(shader + kEShaderFlags, flags)) {
        return false;
    }
    uint32_t textures = 0;
    if (!ReadPointer(shader + kEShaderTextures, textures)) {
        return false;
    }
    if ((flags & kEShaderMultiFlag) == 0) {
        return ReadPointer(textures, texture);
    }
    uint8_t loaded = 0, index = 0;
    uint32_t list = 0;
    if (!ReadByte(textures + 0x1C, loaded) || loaded == 0 || !ReadPointer(textures + 0x04, list) ||
        !ReadByte(shader + kEShaderMultiIndex, index)) {
        return false;
    }
    return ReadPointer(list + index * 4u, texture);
}

void Scan() {
    g_known.clear();
    uint32_t instance = 0;
    if (!ReadPointer(kButtonImagesInstance, instance)) {
        return;
    }
    for (uint32_t button = 0; button < kButtonCount; ++button) {
        if (kIcons[button].first == Part::None) {
            continue;
        }
        uint32_t erShader = 0, texture = 0, base = 0, image = 0;
        if (!ReadPointer(instance + kShaderCacheOffset + button * 4u, erShader) || !ShaderTexture(erShader, texture) ||
            !ReadPointer(texture + kNgcTextureBase, base) || !ReadPointer(base + kTextureBaseImage, image)) {
            continue;
        }
        const uint32_t texObj = base + kTextureBaseTexObj;
        const bool seen = std::any_of(g_known.begin(), g_known.end(), [&](const Known& k) { return k.texObj == texObj; });
        if (!seen) {
            g_known.push_back({texObj, Physical(image), static_cast<uint8_t>(button)});
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What to draw for each part, from the current keys
// ---------------------------------------------------------------------------------------------
enum class Shape : uint8_t { Key, Arrow, Arrows4, Mouse };
enum class MouseButton : uint8_t { Left, Right, Wheel };
struct Visual {
    Shape shape = Shape::Key;
    std::string label;
    int direction = 0;  // Arrow: 0 up, 1 down, 2 left, 3 right
    MouseButton button = MouseButton::Left;  // Mouse: the lit button
    int mouseArrow = -1;                     // Mouse: arrow beside it, as `direction`, or none
};

Visual MouseVisual(MouseButton button, int arrow = -1) {
    Visual visual{Shape::Mouse};
    visual.button = button;
    visual.mouseArrow = arrow;
    return visual;
}

using KeyboardBindings::Action;

SDL_Scancode FirstKey(Action action) {
    for (const SDL_Scancode key : KeyboardBindings::Keys(action)) {
        if (key != SDL_SCANCODE_UNKNOWN) return key;
    }
    return SDL_SCANCODE_UNKNOWN;
}

int ArrowDirection(SDL_Scancode key) {
    switch (key) {
    case SDL_SCANCODE_UP: return 0;
    case SDL_SCANCODE_DOWN: return 1;
    case SDL_SCANCODE_LEFT: return 2;
    case SDL_SCANCODE_RIGHT: return 3;
    default: return -1;
    }
}

std::string ShortName(SDL_Scancode key) {
    switch (key) {
    case SDL_SCANCODE_ESCAPE: return "Esc";
    case SDL_SCANCODE_RETURN: case SDL_SCANCODE_KP_ENTER: return "Enter";
    case SDL_SCANCODE_BACKSPACE: return "Bksp";
    case SDL_SCANCODE_SPACE: return "Space";
    case SDL_SCANCODE_TAB: return "Tab";
    case SDL_SCANCODE_LSHIFT: case SDL_SCANCODE_RSHIFT: return "Shift";
    case SDL_SCANCODE_LCTRL: case SDL_SCANCODE_RCTRL: return "Ctrl";
    case SDL_SCANCODE_LALT: case SDL_SCANCODE_RALT: return "Alt";
    case SDL_SCANCODE_CAPSLOCK: return "Caps";
    case SDL_SCANCODE_DELETE: return "Del";
    case SDL_SCANCODE_INSERT: return "Ins";
    case SDL_SCANCODE_PAGEUP: return "PgUp";
    case SDL_SCANCODE_PAGEDOWN: return "PgDn";
    default: break;
    }
    std::string name = SDL_GetScancodeName(key);
    if (name.rfind("Keypad ", 0) == 0) name = "Num" + name.substr(7);
    for (char& c : name) c = static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
    return name;
}

Visual KeyVisual(Action action, const char* fallback) {
    const SDL_Scancode key = FirstKey(action);
    if (key == SDL_SCANCODE_UNKNOWN) return {Shape::Key, fallback};
    if (const int dir = ArrowDirection(key); dir >= 0) return {Shape::Arrow, {}, dir};
    return {Shape::Key, ShortName(key)};
}

// Four keys as one cap: the arrow cross when they are the arrow keys, else their names ("WASD").
Visual FourKeys(Action up, Action left, Action down, Action right, const char* fallback) {
    const std::array<SDL_Scancode, 4> keys = {FirstKey(up), FirstKey(left), FirstKey(down), FirstKey(right)};
    if (keys[0] == SDL_SCANCODE_UP && keys[1] == SDL_SCANCODE_LEFT && keys[2] == SDL_SCANCODE_DOWN &&
        keys[3] == SDL_SCANCODE_RIGHT) {
        return {Shape::Arrows4};
    }
    std::string label;
    for (const SDL_Scancode key : keys) {
        if (key == SDL_SCANCODE_UNKNOWN) return {Shape::Key, fallback};
        const std::string name = ShortName(key);
        if (name.size() != 1) return {Shape::Key, fallback};
        label += name;
    }
    return {Shape::Key, label};
}

Visual Resolve(Part part) {
    switch (part) {
    case Part::A: return MouseVisual(MouseButton::Left);
    case Part::Z: return FirstKey(Action::Z) == SDL_SCANCODE_UNKNOWN ? MouseVisual(MouseButton::Left) : KeyVisual(Action::Z, "Z");
    case Part::B: return KeyVisual(Action::B, "B");
    case Part::C: return KeyVisual(Action::C, "C");
    case Part::One: return KeyVisual(Action::One, "1");
    case Part::Two: return KeyVisual(Action::Two, "2");
    case Part::Minus: return KeyVisual(Action::Minus, "-");
    case Part::Up: return KeyVisual(Action::Up, "Up");
    case Part::Down: return KeyVisual(Action::Down, "Down");
    case Part::Left: return KeyVisual(Action::Left, "Left");
    case Part::Right: return KeyVisual(Action::Right, "Right");
    case Part::Dpad: return FourKeys(Action::Up, Action::Left, Action::Down, Action::Right, "D-pad");
    case Part::Stick: return FourKeys(Action::StickUp, Action::StickLeft, Action::StickDown, Action::StickRight, "Move");
    // With the mouse camera on, these tips point at the mouse: right button + drag turns, the
    // wheel moves closer and farther (castaway_camera.cpp). Otherwise the D-pad does it.
    case Part::LookAround:
        return CastawayCamera::Enabled() ? MouseVisual(MouseButton::Right) : Resolve(Part::Dpad);
    case Part::LookLeft:
        return CastawayCamera::Enabled() ? MouseVisual(MouseButton::Right, 2) : Resolve(Part::Left);
    case Part::LookRight:
        return CastawayCamera::Enabled() ? MouseVisual(MouseButton::Right, 3) : Resolve(Part::Right);
    case Part::ZoomIn:
        return CastawayCamera::Enabled() ? MouseVisual(MouseButton::Wheel, 0) : Resolve(Part::Up);
    case Part::ZoomOut:
        return CastawayCamera::Enabled() ? MouseVisual(MouseButton::Wheel, 1) : Resolve(Part::Down);
    case Part::None: break;
    }
    return {};
}

uint64_t KeysSignature() {
    uint64_t hash = 1469598103934665603ull;
    for (size_t action = 0; action < KeyboardBindings::kActionCount; ++action) {
        for (const SDL_Scancode key : KeyboardBindings::Keys(static_cast<Action>(action))) {
            hash = (hash ^ static_cast<uint64_t>(key)) * 1099511628211ull;
        }
    }
    return (hash ^ (CastawayCamera::Enabled() ? 1u : 0u)) * 1099511628211ull;
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------
struct Color {
    float r, g, b, a;
};
constexpr Color kInk{0.15f, 0.19f, 0.23f, 1.0f};        // outline and label
constexpr Color kLip{0.64f, 0.70f, 0.74f, 1.0f};        // keycap side
constexpr Color kFaceTop{1.0f, 1.0f, 1.0f, 1.0f};
constexpr Color kFaceBottom{0.88f, 0.91f, 0.93f, 1.0f};
constexpr Color kAccent{0.29f, 0.55f, 0.58f, 1.0f};     // the Options panel's teal
constexpr Color kHalo{1.0f, 1.0f, 1.0f, 0.85f};         // behind the "+" of two-part icons

struct Canvas {
    int width = 0, height = 0;
    std::vector<Color> pixels;

    Canvas(int w, int h) : width(w), height(h), pixels(static_cast<size_t>(w) * h, Color{0, 0, 0, 0}) {}

    void Blend(int x, int y, Color c, float coverage) {
        if (x < 0 || y < 0 || x >= width || y >= height) return;
        const float a = std::clamp(c.a * coverage, 0.0f, 1.0f);
        if (a <= 0.0f) return;
        Color& d = pixels[static_cast<size_t>(y) * width + x];
        const float outA = a + d.a * (1.0f - a);
        if (outA <= 0.0f) return;
        d.r = (c.r * a + d.r * d.a * (1.0f - a)) / outA;
        d.g = (c.g * a + d.g * d.a * (1.0f - a)) / outA;
        d.b = (c.b * a + d.b * d.a * (1.0f - a)) / outA;
        d.a = outA;
    }
};

float RoundRectDistance(float px, float py, float x0, float y0, float x1, float y1, float radius) {
    const float cx = (x0 + x1) * 0.5f, cy = (y0 + y1) * 0.5f;
    radius = std::min({radius, (x1 - x0) * 0.5f, (y1 - y0) * 0.5f});
    const float qx = std::fabs(px - cx) - ((x1 - x0) * 0.5f - radius);
    const float qy = std::fabs(py - cy) - ((y1 - y0) * 0.5f - radius);
    const float ox = std::max(qx, 0.0f), oy = std::max(qy, 0.0f);
    return std::sqrt(ox * ox + oy * oy) + std::min(std::max(qx, qy), 0.0f) - radius;
}

// Fills a rounded rectangle; `bottom` != top gives a vertical gradient.
void FillRoundRect(Canvas& canvas, float x0, float y0, float x1, float y1, float radius, Color top, Color bottom) {
    const int ix0 = std::max(0, static_cast<int>(std::floor(x0)) - 1), ix1 = std::min(canvas.width, static_cast<int>(std::ceil(x1)) + 1);
    const int iy0 = std::max(0, static_cast<int>(std::floor(y0)) - 1), iy1 = std::min(canvas.height, static_cast<int>(std::ceil(y1)) + 1);
    for (int y = iy0; y < iy1; ++y) {
        const float t = std::clamp((y + 0.5f - y0) / std::max(1.0f, y1 - y0), 0.0f, 1.0f);
        const Color c{top.r + (bottom.r - top.r) * t, top.g + (bottom.g - top.g) * t, top.b + (bottom.b - top.b) * t,
                      top.a + (bottom.a - top.a) * t};
        for (int x = ix0; x < ix1; ++x) {
            const float d = RoundRectDistance(x + 0.5f, y + 0.5f, x0, y0, x1, y1, radius);
            canvas.Blend(x, y, c, std::clamp(0.5f - d, 0.0f, 1.0f));
        }
    }
}

// Fills the triangle (ax,ay)-(bx,by)-(cx,cy) with 4x4 supersampling.
void FillTriangle(Canvas& canvas, float ax, float ay, float bx, float by, float cx, float cy, Color color) {
    const auto edge = [](float x0, float y0, float x1, float y1, float px, float py) {
        return (x1 - x0) * (py - y0) - (y1 - y0) * (px - x0);
    };
    const float area = edge(ax, ay, bx, by, cx, cy);
    if (std::fabs(area) < 1e-3f) return;
    const int ix0 = std::max(0, static_cast<int>(std::floor(std::min({ax, bx, cx}))));
    const int ix1 = std::min(canvas.width, static_cast<int>(std::ceil(std::max({ax, bx, cx}))));
    const int iy0 = std::max(0, static_cast<int>(std::floor(std::min({ay, by, cy}))));
    const int iy1 = std::min(canvas.height, static_cast<int>(std::ceil(std::max({ay, by, cy}))));
    for (int y = iy0; y < iy1; ++y) {
        for (int x = ix0; x < ix1; ++x) {
            int inside = 0;
            for (int sy = 0; sy < 4; ++sy) {
                for (int sx = 0; sx < 4; ++sx) {
                    const float px = x + (sx + 0.5f) / 4.0f, py = y + (sy + 0.5f) / 4.0f;
                    const float w0 = edge(bx, by, cx, cy, px, py), w1 = edge(cx, cy, ax, ay, px, py),
                                w2 = edge(ax, ay, bx, by, px, py);
                    if (area > 0 ? (w0 >= 0 && w1 >= 0 && w2 >= 0) : (w0 <= 0 && w1 <= 0 && w2 <= 0)) ++inside;
                }
            }
            canvas.Blend(x, y, color, inside / 16.0f);
        }
    }
}

// Arrow pointing `direction` (0 up, 1 down, 2 left, 3 right), centred on (cx, cy).
void FillArrow(Canvas& canvas, float cx, float cy, float size, int direction, Color color) {
    const float h = size * 0.5f, w = size * 0.58f;
    switch (direction) {
    case 0: FillTriangle(canvas, cx, cy - h, cx + w, cy + h, cx - w, cy + h, color); break;
    case 1: FillTriangle(canvas, cx, cy + h, cx - w, cy - h, cx + w, cy - h, color); break;
    case 2: FillTriangle(canvas, cx - h, cy, cx + h, cy - w, cx + h, cy + w, color); break;
    default: FillTriangle(canvas, cx + h, cy, cx - h, cy + w, cx - h, cy - w, color); break;
    }
}

// The key labels' typeface: the Options panel's, then common Windows fallbacks.
struct Font {
    bool loaded = false;
    std::vector<unsigned char> data;
    stbtt_fontinfo info{};
};
Font& LabelFont() {
    static Font font = [] {
        Font f;
        for (const char* path : {"C:/Windows/Fonts/trebucbd.ttf", "C:/Windows/Fonts/arialbd.ttf",
                                 "C:/Windows/Fonts/segoeuib.ttf"}) {
            FILE* file = std::fopen(path, "rb");
            if (!file) continue;
            std::fseek(file, 0, SEEK_END);
            const long size = std::ftell(file);
            std::fseek(file, 0, SEEK_SET);
            f.data.resize(size > 0 ? static_cast<size_t>(size) : 0);
            const bool read = size > 0 && std::fread(f.data.data(), 1, f.data.size(), file) == f.data.size();
            std::fclose(file);
            if (read && stbtt_InitFont(&f.info, f.data.data(), stbtt_GetFontOffsetForIndex(f.data.data(), 0))) {
                f.loaded = true;
                break;
            }
        }
        return f;
    }();
    return font;
}

// Width of `text` at a cap height of `capHeight` pixels.
float TextWidth(const std::string& text, float capHeight) {
    Font& font = LabelFont();
    if (!font.loaded || text.empty()) return 0.0f;
    int x0, y0, x1, y1;
    stbtt_GetCodepointBox(&font.info, 'H', &x0, &y0, &x1, &y1);
    const float scale = capHeight / static_cast<float>(std::max(1, y1));
    float width = 0.0f;
    for (size_t i = 0; i < text.size(); ++i) {
        int advance, bearing;
        stbtt_GetCodepointHMetrics(&font.info, static_cast<unsigned char>(text[i]), &advance, &bearing);
        width += advance * scale;
        if (i + 1 < text.size()) {
            width += stbtt_GetCodepointKernAdvance(&font.info, static_cast<unsigned char>(text[i]),
                                                   static_cast<unsigned char>(text[i + 1])) * scale;
        }
    }
    return width;
}

// Draws `text` centred on (cx, cy), capitals `capHeight` pixels tall.
void DrawText(Canvas& canvas, const std::string& text, float cx, float cy, float capHeight, Color color) {
    Font& font = LabelFont();
    if (!font.loaded || text.empty()) return;
    int bx0, by0, bx1, by1;
    stbtt_GetCodepointBox(&font.info, 'H', &bx0, &by0, &bx1, &by1);
    const float scale = capHeight / static_cast<float>(std::max(1, by1));
    float pen = cx - TextWidth(text, capHeight) * 0.5f;
    const float baseline = cy + capHeight * 0.5f;
    std::vector<unsigned char> glyph;
    for (size_t i = 0; i < text.size(); ++i) {
        const int codepoint = static_cast<unsigned char>(text[i]);
        const float shift = pen - std::floor(pen);
        int x0, y0, x1, y1;
        stbtt_GetCodepointBitmapBoxSubpixel(&font.info, codepoint, scale, scale, shift, 0.0f, &x0, &y0, &x1, &y1);
        const int w = x1 - x0, h = y1 - y0;
        if (w > 0 && h > 0) {
            glyph.assign(static_cast<size_t>(w) * h, 0);
            stbtt_MakeCodepointBitmapSubpixel(&font.info, glyph.data(), w, h, w, scale, scale, shift, 0.0f, codepoint);
            const int ox = static_cast<int>(std::floor(pen)) + x0;
            const int oy = static_cast<int>(std::lround(baseline)) + y0;
            for (int y = 0; y < h; ++y) {
                for (int x = 0; x < w; ++x) {
                    canvas.Blend(ox + x, oy + y, color, glyph[static_cast<size_t>(y) * w + x] / 255.0f);
                }
            }
        }
        int advance, bearing;
        stbtt_GetCodepointHMetrics(&font.info, codepoint, &advance, &bearing);
        pen += advance * scale;
        if (i + 1 < text.size()) {
            pen += stbtt_GetCodepointKernAdvance(&font.info, codepoint, static_cast<unsigned char>(text[i + 1])) * scale;
        }
    }
}

// Natural width of a part drawn `size` pixels tall.
float PartWidth(const Visual& visual, float size) {
    switch (visual.shape) {
    case Shape::Mouse: return size * (visual.mouseArrow >= 0 ? 1.14f : 0.72f);
    case Shape::Key: {
        const float cap = size * (visual.label.size() <= 1 ? 0.40f : 0.30f);
        return std::max(size, TextWidth(visual.label, cap) + size * 0.46f);
    }
    default: return size;
    }
}

// A keycap: dark outline, grey side showing below a light face, the label or arrows on the face.
void DrawKey(Canvas& canvas, const Visual& visual, float x0, float y0, float w, float h) {
    const float border = std::max(1.5f, h * 0.06f);
    const float radius = h * 0.22f;
    const float lip = h * 0.11f;
    FillRoundRect(canvas, x0, y0, x0 + w, y0 + h, radius, kInk, kInk);
    FillRoundRect(canvas, x0 + border, y0 + border, x0 + w - border, y0 + h - border, radius - border, kLip, kLip);
    const float fx0 = x0 + border, fy0 = y0 + border, fx1 = x0 + w - border, fy1 = y0 + h - border - lip;
    FillRoundRect(canvas, fx0, fy0, fx1, fy1, radius - border, kFaceTop, kFaceBottom);
    const float cx = (fx0 + fx1) * 0.5f, cy = (fy0 + fy1) * 0.5f, faceH = fy1 - fy0;
    if (visual.shape == Shape::Arrow) {
        FillArrow(canvas, cx, cy, faceH * 0.46f, visual.direction, kInk);
    } else if (visual.shape == Shape::Arrows4) {
        const float s = faceH * 0.24f, d = faceH * 0.25f;
        FillArrow(canvas, cx, cy - d, s, 0, kInk);
        FillArrow(canvas, cx, cy + d, s, 1, kInk);
        FillArrow(canvas, cx - d, cy, s, 2, kInk);
        FillArrow(canvas, cx + d, cy, s, 3, kInk);
    } else {
        // Punctuation sits low and small next to letters; "-" and "=" get a bigger size.
        const bool small = visual.label == "-" || visual.label == "=";
        float cap = h * (small ? 0.62f : visual.label.size() <= 1 ? 0.40f : 0.30f);
        const float room = (fx1 - fx0) - h * 0.24f;
        const float width = TextWidth(visual.label, cap);
        if (width > room && width > 0.0f) cap *= room / width;
        DrawText(canvas, visual.label, cx, cy, cap, kInk);
    }
}

// A mouse seen from above with one button (or the wheel) lit, and maybe an arrow beside it: on
// the left for "left", on the right otherwise.
void DrawMouse(Canvas& canvas, const Visual& visual, float x0, float y0, float h) {
    const float w = h * 0.72f;
    const float arrowRoom = h * 0.42f;
    if (visual.mouseArrow == 2) x0 += arrowRoom;
    const float border = std::max(1.5f, h * 0.06f);
    const float radius = w * 0.5f;
    const float split = y0 + h * 0.44f;
    const float mid = x0 + w * 0.5f;
    FillRoundRect(canvas, x0, y0, x0 + w, y0 + h, radius, kInk, kInk);
    FillRoundRect(canvas, x0 + border, y0 + border, x0 + w - border, y0 + h - border, radius - border, kFaceTop, kFaceBottom);
    if (visual.button != MouseButton::Wheel) {
        // The lit button: the body's inner shape above the split, on its side of the middle.
        const bool left = visual.button == MouseButton::Left;
        for (int y = std::max(0, static_cast<int>(y0)); y < std::min(canvas.height, static_cast<int>(std::ceil(split))); ++y) {
            for (int x = std::max(0, static_cast<int>(x0)); x < std::min(canvas.width, static_cast<int>(std::ceil(x0 + w))); ++x) {
                const float d = RoundRectDistance(x + 0.5f, y + 0.5f, x0 + border, y0 + border, x0 + w - border,
                                                  y0 + h - border, radius - border);
                const float side = left ? mid - (x + 0.5f) : (x + 0.5f) - mid;
                const float coverage = std::clamp(0.5f - d, 0.0f, 1.0f) * std::clamp(split - (y + 0.5f), 0.0f, 1.0f) *
                                       std::clamp(side, 0.0f, 1.0f);
                canvas.Blend(x, y, kAccent, coverage);
            }
        }
    }
    const float line = border * 0.8f;
    FillRoundRect(canvas, mid - line * 0.5f, y0 + border, mid + line * 0.5f, split, 0.0f, kInk, kInk);
    FillRoundRect(canvas, x0 + border, split - line * 0.5f, x0 + w - border, split + line * 0.5f, 0.0f, kInk, kInk);
    if (visual.button == MouseButton::Wheel) {
        const float ww = w * 0.2f;
        FillRoundRect(canvas, mid - ww * 0.5f - line, y0 + h * 0.12f - line, mid + ww * 0.5f + line, y0 + h * 0.36f + line,
                      ww, kInk, kInk);
        FillRoundRect(canvas, mid - ww * 0.5f, y0 + h * 0.12f, mid + ww * 0.5f, y0 + h * 0.36f, ww * 0.5f, kAccent, kAccent);
    }
    if (visual.mouseArrow >= 0) {
        const float ax = visual.mouseArrow == 2 ? x0 - arrowRoom * 0.5f : x0 + w + arrowRoom * 0.5f;
        const float ay = visual.button == MouseButton::Wheel ? y0 + h * 0.3f : y0 + h * 0.5f;
        FillArrow(canvas, ax, ay, h * 0.36f, visual.mouseArrow, kHalo);
        FillArrow(canvas, ax, ay, h * 0.26f, visual.mouseArrow, kInk);
    }
}

void DrawPlus(Canvas& canvas, float cx, float cy, float size) {
    const float arm = size * 0.5f, bar = std::max(2.0f, size * 0.22f), halo = std::max(1.5f, size * 0.1f);
    FillRoundRect(canvas, cx - arm - halo, cy - bar * 0.5f - halo, cx + arm + halo, cy + bar * 0.5f + halo, bar, kHalo, kHalo);
    FillRoundRect(canvas, cx - bar * 0.5f - halo, cy - arm - halo, cx + bar * 0.5f + halo, cy + arm + halo, bar, kHalo, kHalo);
    FillRoundRect(canvas, cx - arm, cy - bar * 0.5f, cx + arm, cy + bar * 0.5f, bar * 0.5f, kInk, kInk);
    FillRoundRect(canvas, cx - bar * 0.5f, cy - arm, cx + bar * 0.5f, cy + arm, bar * 0.5f, kInk, kInk);
}

// The whole icon on a transparent `width` x `height` canvas, parts side by side and centred.
Canvas DrawIcon(const Icon& icon, int width, int height) {
    Canvas canvas(width, height);
    std::vector<Visual> parts{Resolve(icon.first)};
    if (icon.second != Part::None) parts.push_back(Resolve(icon.second));
    float size = height * 0.9f;
    const auto total = [&](float s) {
        float sum = 0.0f;
        for (const Visual& v : parts) sum += PartWidth(v, s);
        return sum + (parts.size() - 1) * s * 0.5f;
    };
    const float available = width * 0.96f;
    if (total(size) > available) size *= available / total(size);
    float x = (width - total(size)) * 0.5f;
    const float y = (height - size) * 0.5f;
    for (size_t i = 0; i < parts.size(); ++i) {
        const float w = PartWidth(parts[i], size);
        if (parts[i].shape == Shape::Mouse) {
            DrawMouse(canvas, parts[i], x, y, size);
        } else {
            DrawKey(canvas, parts[i], x, y, w, size);
        }
        x += w;
        if (i + 1 < parts.size()) {
            DrawPlus(canvas, x + size * 0.25f, height * 0.5f, size * 0.32f);
            x += size * 0.5f;
        }
    }
    return canvas;
}

// RGBA8 bytes with the full mip chain, each level the alpha-weighted 2x2 average of the last.
std::vector<uint8_t> MipChain(const Canvas& canvas, int& levels) {
    std::vector<uint8_t> out;
    std::vector<Color> level = canvas.pixels;
    int w = canvas.width, h = canvas.height;
    levels = 0;
    while (true) {
        // Rows bottom first: Apt draws button pictures with the texture's rows reversed.
        for (int y = h - 1; y >= 0; --y) for (int x = 0; x < w; ++x) {
            const Color& c = level[static_cast<size_t>(y) * w + x];
            out.push_back(static_cast<uint8_t>(std::lround(std::clamp(c.r, 0.0f, 1.0f) * 255.0f)));
            out.push_back(static_cast<uint8_t>(std::lround(std::clamp(c.g, 0.0f, 1.0f) * 255.0f)));
            out.push_back(static_cast<uint8_t>(std::lround(std::clamp(c.b, 0.0f, 1.0f) * 255.0f)));
            out.push_back(static_cast<uint8_t>(std::lround(std::clamp(c.a, 0.0f, 1.0f) * 255.0f)));
        }
        ++levels;
        if (w == 1 && h == 1) break;
        const int nw = std::max(1, w / 2), nh = std::max(1, h / 2);
        std::vector<Color> next(static_cast<size_t>(nw) * nh);
        for (int y = 0; y < nh; ++y) {
            for (int x = 0; x < nw; ++x) {
                Color sum{0, 0, 0, 0};
                for (int dy = 0; dy < 2; ++dy) {
                    for (int dx = 0; dx < 2; ++dx) {
                        const Color& c = level[static_cast<size_t>(std::min(h - 1, y * 2 + dy)) * w + std::min(w - 1, x * 2 + dx)];
                        sum.r += c.r * c.a;
                        sum.g += c.g * c.a;
                        sum.b += c.b * c.a;
                        sum.a += c.a;
                    }
                }
                Color& d = next[static_cast<size_t>(y) * nw + x];
                d = sum.a > 0.0f ? Color{sum.r / sum.a, sum.g / sum.a, sum.b / sum.a, sum.a / 4.0f} : Color{0, 0, 0, 0};
            }
        }
        level = std::move(next);
        w = nw;
        h = nh;
    }
    return out;
}

// ---------------------------------------------------------------------------------------------
// Host textures
// ---------------------------------------------------------------------------------------------
struct Picture {
    GXTexObj texObj{};
    std::vector<uint8_t> pixels;
    uint64_t signature = 0;
    bool logged = false;
};
std::map<uint64_t, std::unique_ptr<Picture>> g_pictures;
// Pixels replaced by a redraw stay alive a while: the GPU upload may still read them.
std::deque<std::vector<uint8_t>> g_retired;
constexpr size_t kRetiredKept = 64;

GXTexObj* PictureFor(uint8_t button, uint16_t sourceWidth, uint16_t sourceHeight) {
    // Same shape as the game's picture, scaled by a power of two to about 256 pixels.
    int width = sourceWidth, height = sourceHeight;
    while (std::max(width, height) * 2 <= 256) {
        width *= 2;
        height *= 2;
    }
    const uint64_t key = (static_cast<uint64_t>(button) << 32) | (static_cast<uint64_t>(width) << 16) | static_cast<uint64_t>(height);
    std::unique_ptr<Picture>& slot = g_pictures[key];
    if (!slot) slot = std::make_unique<Picture>();
    Picture& picture = *slot;
    // Keycaps need the label font; without one, keep the game's picture.
    if (!LabelFont().loaded) {
        for (const Part part : {kIcons[button].first, kIcons[button].second}) {
            if (part != Part::None && Resolve(part).shape == Shape::Key) return nullptr;
        }
    }
    const uint64_t signature = KeysSignature();
    if (picture.pixels.empty() || picture.signature != signature) {
        int levels = 0;
        std::vector<uint8_t> pixels = MipChain(DrawIcon(kIcons[button], width, height), levels);
        if (!picture.pixels.empty()) {
            g_retired.push_back(std::move(picture.pixels));
            if (g_retired.size() > kRetiredKept) g_retired.pop_front();
        }
        picture.pixels = std::move(pixels);
        picture.signature = signature;
        GXInitTexObj(&picture.texObj, picture.pixels.data(), static_cast<u16>(width), static_cast<u16>(height),
                     GX_TF_RGBA8_PC, GX_CLAMP, GX_CLAMP, GX_TRUE);
        GXInitTexObjLOD(&picture.texObj, GX_LIN_MIP_LIN, GX_LINEAR, 0.0f, static_cast<float>(levels - 1), 0.0f,
                        GX_FALSE, GX_FALSE, GX_ANISO_1);
    }
    if (!picture.logged) {
        picture.logged = true;
        RT_LOGF(RT_TAG_GX, "button icon 0x%02X: game picture %ux%u, drawn %dx%d%s\n", button, sourceWidth,
                sourceHeight, width, height, LabelFont().loaded ? "" : " (no label font)");
    }
    return &picture.texObj;
}

} // namespace

bool Enabled() noexcept {
    int value = g_enabled.load(std::memory_order_relaxed);
    if (value < 0) {
        value = RuntimeConfigFile::PcButtonIcons() ? 1 : 0;
        g_enabled.store(value, std::memory_order_relaxed);
    }
    return value != 0;
}

void SetEnabled(bool enabled) noexcept {
    g_enabled.store(enabled ? 1 : 0, std::memory_order_relaxed);
    RuntimeConfigFile::SetPcButtonIcons(enabled);
}

void TexObjInitialized() noexcept {
    g_rescan = true;
}

GXTexObj* Replacement(uint32_t texObj, uint32_t dataAddr, uint16_t width, uint16_t height) noexcept {
    if (!Enabled()) return nullptr;
    if (g_rescan || ++g_callsSinceScan >= kRescanEveryCalls) {
        g_rescan = false;
        g_callsSinceScan = 0;
        Scan();
    }
    for (const Known& known : g_known) {
        if (known.texObj == texObj && known.image == Physical(dataAddr)) {
            try {
                return PictureFor(known.button, width, height);
            } catch (...) {
                return nullptr;
            }
        }
    }
    return nullptr;
}

} // namespace CastawayButtonIcons
