// GX entry points Castaway calls that Mario Kart Wii never did (their MKWii
// versions were GX_FATAL_STUBs). Addresses are Castaway's (symbols.txt).
#include "gx_internal.h"
#include "hle_stubs.h"

namespace {
uint32_t g_breakPtCallback = 0;
bool g_breakPtPending = false;
}

// The HLE FIFO is consumed as it is written, so an armed CP breakpoint has
// always been reached by the time anything can look. The breakpoint interrupt
// is delivered at the next safe point (see castaway_engine.cpp) rather than
// inside GXEnableBreakPt, matching hardware where it arrives asynchronously.
extern "C" uint32_t Castaway_TakePendingBreakPtCallback() {
    if (!g_breakPtPending) {
        return 0;
    }
    g_breakPtPending = false;
    return g_breakPtCallback;
}

// GXSetBreakPtCallback: records the callback the deferred breakpoint interrupt
// above invokes; returns the previous one.
extern "C" uint32_t GXSetBreakPtCallback_Castaway(uint32_t callback) {
    const uint32_t previous = g_breakPtCallback;
    g_breakPtCallback = callback;
    return previous;
}
PPC_NATIVE_OVERRIDE(803774EC, GXSetBreakPtCallback_Castaway, uint32_t, (uint32_t callback), (callback));

// Performance counters, CP breakpoints and EFB poke modes: the HLE GPU has none
// of these, so the calls only need to succeed (the reads are separate entry points).
extern "C" void GXSetGPMetric_Castaway(uint32_t perf0, uint32_t perf1) { (void)perf0; (void)perf1; }
PPC_NATIVE_OVERRIDE_VOID(8037CDFC, GXSetGPMetric_Castaway, (uint32_t perf0, uint32_t perf1), (perf0, perf1));
extern "C" void GXClearGPMetric_Castaway() {  }
PPC_NATIVE_OVERRIDE_VOID(8037D628, GXClearGPMetric_Castaway, (), ());
extern "C" void GXEnableBreakPt_Castaway(uint32_t breakPt) { (void)breakPt; g_breakPtPending = true; }
PPC_NATIVE_OVERRIDE_VOID(80377530, GXEnableBreakPt_Castaway, (uint32_t breakPt), (breakPt));
extern "C" void GXDisableBreakPt_Castaway() { g_breakPtPending = false; }
PPC_NATIVE_OVERRIDE_VOID(803775D0, GXDisableBreakPt_Castaway, (), ());
extern "C" void GXPokeAlphaMode_Castaway(uint32_t func, uint32_t threshold) { (void)func; (void)threshold; }
PPC_NATIVE_OVERRIDE_VOID(80378F3C, GXPokeAlphaMode_Castaway, (uint32_t func, uint32_t threshold), (func, threshold));
extern "C" void GXPokeAlphaUpdate_Castaway(uint32_t enable) { (void)enable; }
PPC_NATIVE_OVERRIDE_VOID(80378F64, GXPokeAlphaUpdate_Castaway, (uint32_t enable), (enable));
extern "C" void GXPokeBlendMode_Castaway(uint32_t type, uint32_t src, uint32_t dst, uint32_t op) { (void)type; (void)src; (void)dst; (void)op; }
PPC_NATIVE_OVERRIDE_VOID(80378F78, GXPokeBlendMode_Castaway, (uint32_t type, uint32_t src, uint32_t dst, uint32_t op), (type, src, dst, op));
extern "C" void GXPokeColorUpdate_Castaway(uint32_t enable) { (void)enable; }
PPC_NATIVE_OVERRIDE_VOID(80378FD4, GXPokeColorUpdate_Castaway, (uint32_t enable), (enable));
extern "C" void GXPokeDstAlpha_Castaway(uint32_t enable, uint32_t alpha) { (void)enable; (void)alpha; }
PPC_NATIVE_OVERRIDE_VOID(80378FE8, GXPokeDstAlpha_Castaway, (uint32_t enable, uint32_t alpha), (enable, alpha));
extern "C" void GXPokeDither_Castaway(uint32_t enable) { (void)enable; }
PPC_NATIVE_OVERRIDE_VOID(80379000, GXPokeDither_Castaway, (uint32_t enable), (enable));
extern "C" void GXPokeZMode_Castaway(uint32_t compare, uint32_t func, uint32_t update) { (void)compare; (void)func; (void)update; }
PPC_NATIVE_OVERRIDE_VOID(80379014, GXPokeZMode_Castaway, (uint32_t compare, uint32_t func, uint32_t update), (compare, func, update));
