// Castaway link shims for MKWii guest functions that HLE code still names but
// that do not exist in Castaway (their hooks are disabled by
// projects/castaway/remap_hle.py, so these are never reached at runtime).
#include "ppc_runtime.h"

#define CASTAWAY_MISSING_GUEST(addr) \
    extern "C" __attribute__((weak)) void func_##addr(CpuContext* ctx) { (void)ctx; }

CASTAWAY_MISSING_GUEST(8012B830)  // AXFXReverbStdExpCallback
CASTAWAY_MISSING_GUEST(801D8D30)  // NHTTPStartup
CASTAWAY_MISSING_GUEST(801D9E94)  // NHTTPi_GetSystemInfoP
CASTAWAY_MISSING_GUEST(8055531C)  // StaticR.rel prolog (Castaway has no RELs)
