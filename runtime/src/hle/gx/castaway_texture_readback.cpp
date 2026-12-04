// Brings a GPU texture copy back to guest RAM before the game reads that texture on the CPU.
//
// The game makes some pictures by drawing into the EFB and copying it into a texture with
// GXCopyTex: the Sim's portrait (CharacterImageMaker::CreateImage, shown in the pause menu and
// saved with the game) is one. Aurora keeps those copies on the GPU and only downloads one when
// asked (gx_copy.cpp). The portrait is drawn into an ENgcRenderSurface, whose Deselect copies it
// into the surface's texture; CopyToTexture then memcpy's that image into a new texture, which is
// flipped, toned sepia and converted on the CPU. Without the download the game copied whatever
// bytes were in the surface's buffer before, so the portrait came out as noise or as pieces of
// other textures, and it was saved like that.
//
// The copy lands in the texture's image (ENgcTexture: [[this+0x28]+0x74], the address
// ENgcTexture::CopyFrameBufferIntoTexture and ENgcRenderSurface::Deselect pass to GXCopyTex). It
// is written to RAM before each CPU reader of a texture image: ENgcRenderSurface::CopyToTexture and
// GetImageData (the surface's texture) and TextureUtils::PrepareTextureForUpdateBegin, which
// starts every CPU edit of a texture. A texture with no pending copy costs one lookup.

#include "abi_bridge.h"
#include "gx_internal.h"
#include "memory.h"

#include <aurora/aurora.h>

#include <cstdint>

extern "C" void func_802FA9AC(CpuContext* ctx);  // TextureUtils::PrepareTextureForUpdateBegin(ETexture*)
extern "C" void func_802CC4F0(CpuContext* ctx);  // ENgcRenderSurface::CopyToTexture(ETexture*)
extern "C" void func_802CC4D4(CpuContext* ctx);  // ENgcRenderSurface::GetImageData(void*)

namespace {
constexpr uint32_t kSurfaceTexture = 0x28;  // ENgcRenderSurface -> ETexture
constexpr uint32_t kTextureBase = 0x28;     // ETexture -> ENgcTextureBase
constexpr uint32_t kImageData = 0x74;       // ENgcTextureBase -> image data (GXCopyTex destination)

bool IsGuestPointer(uint32_t address) {
    return (address >= 0x80000000u && address < 0x81800000u) || (address >= 0x90000000u && address < 0x94000000u);
}

// Downloads the pending EFB copy made into this ETexture's image, if there is one.
void FlushTextureCopy(uint32_t texture) {
    if (!IsGuestPointer(texture)) return;
    try {
        const uint32_t base = Memory::Read32(texture + kTextureBase);
        if (!IsGuestPointer(base)) return;
        const uint32_t image = Memory::Read32(base + kImageData);
        if (!IsGuestPointer(image)) return;
        aurora_flush_efb_copy_to_ram(GuestToHostPtr(image));
    } catch (const Memory::AccessViolation&) {
    }
}

uint32_t SurfaceTexture(uint32_t surface) {
    if (!IsGuestPointer(surface)) return 0;
    try {
        return Memory::Read32(surface + kSurfaceTexture);
    } catch (const Memory::AccessViolation&) {
        return 0;
    }
}
} // namespace

extern "C" void TextureUtils_PrepareTextureForUpdateBegin_Castaway(CpuContext* ctx) {
    FlushTextureCopy(ctx->gpr[3]);
    func_802FA9AC(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x802FA9AC, TextureUtils_PrepareTextureForUpdateBegin_Castaway,
                            "TextureUtils_PrepareTextureForUpdateBegin_Castaway");

extern "C" void ENgcRenderSurface_CopyToTexture_Castaway(CpuContext* ctx) {
    FlushTextureCopy(SurfaceTexture(ctx->gpr[3]));
    func_802CC4F0(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x802CC4F0, ENgcRenderSurface_CopyToTexture_Castaway,
                            "ENgcRenderSurface_CopyToTexture_Castaway");

extern "C" void ENgcRenderSurface_GetImageData_Castaway(CpuContext* ctx) {
    FlushTextureCopy(SurfaceTexture(ctx->gpr[3]));
    func_802CC4D4(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x802CC4D4, ENgcRenderSurface_GetImageData_Castaway,
                            "ENgcRenderSurface_GetImageData_Castaway");
