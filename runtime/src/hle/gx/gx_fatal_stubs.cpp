// Auto-generated GX fatal stubs
#include "hle_stubs.h"
#include "runtime_log.h"

namespace {
[[noreturn]] void HaltGX(uint32_t addr, const char* name) {
    const char* symbol = name ? name : "<unknown GX symbol>";
    RT_LOGF(RT_TAG_GX,
            "unimplemented GX entry point: %s at guest address 0x%08X.\n"
            "[gx] This graphics call has no Aurora implementation bound to it yet, so the\n"
            "[gx] runtime cannot continue without silently dropping GPU state. Bind it in\n"
            "[gx] runtime/src/hle/gx/ and remove the stub from gx_fatal_stubs.cpp.\n",
            symbol, addr);
    std::fflush(stderr);
    char message[512]{};
    std::snprintf(message, sizeof(message),
                  "%s at guest address 0x%08X has no Aurora implementation bound to it, so the "
                  "runtime stopped rather than keep rendering with missing GPU state.",
                  symbol, addr);
    ShowRuntimeFatalPopup("the game called an unimplemented graphics function", message);
    std::abort();
}
} // namespace

// Every fatal stub is the same two statements with the address and the symbol
// name substituted, so the body comes from this macro. The registration is
// deliberately still spelled out per entry so the translator's runtime-native
// index sees the literal PPC_NATIVE_OVERRIDE_VOID invocation. Hiding it inside
// this macro would leave the index unable to associate an address with the stub.
#define GX_FATAL_STUB(addr, sym) \
    extern "C" void gx_stub_##addr(CpuContext* ctx) { (void)ctx; HaltGX(0x##addr, sym); }

GX_FATAL_STUB(80375a0c, "__GX__DefaultTexRegionCallback_8016b49c") PPC_NATIVE_OVERRIDE_VOID(80375a0c, gx_stub_80375a0c, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80375b00, "__GX__DefaultTlutRegionCallback_8016b590") PPC_NATIVE_OVERRIDE_VOID(80375b00, gx_stub_80375b00, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80375b24, "__GX__Shutdown_8016b5b4") PPC_NATIVE_OVERRIDE_VOID(80375b24, gx_stub_80375b24, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80376bd4, "GX__CPInterruptHandler_8016c668") PPC_NATIVE_OVERRIDE_VOID(80376bd4, gx_stub_80376bd4, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80377694, "__GX__CleanGPFifo_8016d1fc") PPC_NATIVE_OVERRIDE_VOID(80377694, gx_stub_80377694, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80377ca4, "__GX__SetVCD_8016d814") PPC_NATIVE_OVERRIDE_VOID(80377ca4, gx_stub_80377ca4, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80377d54, "__GX__CalculateVLim_8016d8c4") PPC_NATIVE_OVERRIDE_VOID(80377d54, gx_stub_80377d54, (CpuContext* ctx), (ctx));
// moved to gx_vertex.cpp: GX__GetVtxDesc_8016d9f0
// moved to gx_vertex.cpp: GX__GetVtxDescv_8016dba4
GX_FATAL_STUB(8037845c, "__GX__SetVAT_8016dfcc") PPC_NATIVE_OVERRIDE_VOID(8037845c, gx_stub_8037845c, (CpuContext* ctx), (ctx));
// moved to gx_vertex.cpp: GX__GetVtxAttrFmt_8016e04c
// moved to gx_vertex.cpp: GX__GetVtxAttrFmtv_8016e2b8
GX_FATAL_STUB(80378b40, "__GX__Abort_8016e6e4") PPC_NATIVE_OVERRIDE_VOID(80378b40, gx_stub_80378b40, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(80378ca4, "GX__AbortFrame_8016e848") PPC_NATIVE_OVERRIDE_VOID(80378ca4, gx_stub_80378ca4, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(8037964c, "__GX__SendFlushPrim_8016f23c") PPC_NATIVE_OVERRIDE_VOID(8037964c, gx_stub_8037964c, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(8037c90c, "__GX__SetProjection_80172fd8") PPC_NATIVE_OVERRIDE_VOID(8037c90c, gx_stub_8037c90c, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(8037cbbc, "__GX__SetViewport_801732e8") PPC_NATIVE_OVERRIDE_VOID(8037cbbc, gx_stub_8037cbbc, (CpuContext* ctx), (ctx));
GX_FATAL_STUB(8037CD74, "__GX__SetMatrixIndex_80173544") PPC_NATIVE_OVERRIDE_VOID(8037CD74, gx_stub_8037CD74, (CpuContext* ctx), (ctx));
