// Native sqrt for the game's MSL libm.
//
// MSL's sqrt (0x8041083C) is a tail jump to fdlibm's __ieee754_sqrt (0x804105F0), which computes
// the root one bit at a time: ~55 dependent loop iterations, 2.4% of the game thread in the heavy
// island view. Its result is correctly rounded to nearest, the same as the host's sqrtsd, so for a
// positive normal input (the only case on the hot path) this native gives the same bits and leaves
// the same guest stack bytes and f0 as the translated code. Every other input (zero, negative,
// infinity, NaN, denormal) runs the translated __ieee754_sqrt unchanged, which keeps its errno and
// NaN handling. The volatile GPRs, CR and XER the original leaves behind are dead under the EABI
// and are not reproduced.
//
// This file is built without fast math (MKW_PPC_SEMANTIC_RUNTIME_SOURCES), and the host sqrt is the
// instruction itself (SSE2 sqrtsd on x86-64, fsqrt on arm64; both IEEE correctly rounded), so the
// result does not depend on compiler flags.
// CASTAWAY_VERIFY_SQRT=1 also runs the translated function for every fast-path call and reports any
// difference in f1, f0 or the stack bytes.

#include "abi_bridge.h"
#include "memory.h"

#if defined(__x86_64__)
#include <emmintrin.h>
#elif defined(__aarch64__)
#include <arm_neon.h>
#endif

#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <iostream>

extern "C" void func_804105F0(CpuContext* ctx);  // __ieee754_sqrt, translated

namespace {
// @574 in e_sqrt.s (.sdata2, r2 - 19992): the double 1.0 the original loads into f0 for its
// rounding probe when the root is inexact.
constexpr uint32_t kOneConstantAddr = 0x805E00A8u;

uint64_t Bits(double value)
{
    uint64_t bits;
    std::memcpy(&bits, &value, sizeof(bits));
    return bits;
}

// Whether root * root == x exactly, with integer mantissas (a floating-point residual could be
// flushed to zero by FTZ, which mirrors the guest's NI bit).
bool IsExactRoot(double x, double root)
{
    const uint64_t xb = Bits(x);
    const uint64_t rb = Bits(root);
    const int xExp = static_cast<int>((xb >> 52) & 0x7FF);
    const int rExp = static_cast<int>((rb >> 52) & 0x7FF);
    const uint64_t xMant = (xb & ((1ull << 52) - 1)) | (1ull << 52);
    const uint64_t rMant = (rb & ((1ull << 52) - 1)) | (1ull << 52);
    // root^2 = rMant^2 * 2^(2*rExp - 2150) and x = xMant * 2^(xExp - 1075).
    const int shift = xExp + 1075 - 2 * rExp;
    if (shift < 0 || shift > 60) {
        return false;
    }
    const unsigned __int128 square = static_cast<unsigned __int128>(rMant) * rMant;
    return square == (static_cast<unsigned __int128>(xMant) << shift);
}

bool VerifyEnabled()
{
    static const bool enabled = [] {
        const char* env = std::getenv("CASTAWAY_VERIFY_SQRT");
        return env != nullptr && env[0] == '1';
    }();
    return enabled;
}

void Verify(double x, uint32_t sp, uint32_t r2, uint32_t r13, uint64_t inputF0, uint64_t nativeF0,
            uint64_t nativeF1)
{
    static std::atomic<uint32_t> mismatches{0};
    CpuContext scratch{};
    scratch.gpr[1] = sp;
    scratch.gpr[2] = r2;
    scratch.gpr[13] = r13;
    scratch.fpr[0].raw = inputF0;
    scratch.fpr[1].d = x;
    uint8_t nativeStack[24];
    for (uint32_t i = 0; i < 24; ++i) {
        nativeStack[i] = Memory::Read8(sp - 32 + i);
    }
    func_804105F0(&scratch);
    bool stackSame = true;
    for (uint32_t i = 0; i < 24; ++i) {
        stackSame = stackSame && Memory::Read8(sp - 32 + i) == nativeStack[i];
    }
    if ((scratch.fpr[1].raw != nativeF1 || scratch.fpr[0].raw != nativeF0 || !stackSame) &&
        mismatches.fetch_add(1) < 20) {
        std::cerr << std::hex << "[sqrt] mismatch x=0x" << Bits(x) << " native f1=0x" << nativeF1
                  << " f0=0x" << nativeF0 << " translated f1=0x" << scratch.fpr[1].raw << " f0=0x"
                  << scratch.fpr[0].raw << " stack " << (stackSame ? "same" : "differs") << std::dec
                  << std::endl;
    }
}
} // namespace

// The translator derives this function's register contract from the accesses written here, so
// `ctx` is never passed on: the fallback runs the translated __ieee754_sqrt on a private context
// holding only what it reads (r1, r2, r13, f0, f1) and copies back f0 and f1.
extern "C" void MSL_sqrt_Castaway(CpuContext* ctx)
{
    const double x = ctx->fpr[1].d;
    const uint32_t high = static_cast<uint32_t>(Bits(x) >> 32);
    // Positive normal: exponent field 1..2046 with the sign clear.
    if (high - 0x00100000u >= 0x7FE00000u) [[unlikely]] {
        CpuContext scratch{};
        scratch.gpr[1] = ctx->gpr[1];
        scratch.gpr[2] = ctx->gpr[2];
        scratch.gpr[13] = ctx->gpr[13];
        scratch.fpr[0] = ctx->fpr[0];
        scratch.fpr[1] = ctx->fpr[1];
        func_804105F0(&scratch);
        ctx->fpr[0] = scratch.fpr[0];
        ctx->fpr[1] = scratch.fpr[1];
        return;
    }
#if defined(__x86_64__)
    const double root = _mm_cvtsd_f64(_mm_sqrt_sd(_mm_setzero_pd(), _mm_set_sd(x)));
#elif defined(__aarch64__)
    const double root = vget_lane_f64(vsqrt_f64(vdup_n_f64(x)), 0);
#else
#error "msl_math.cpp needs the host's sqrt instruction"
#endif
    const uint32_t sp = ctx->gpr[1];
    const uint64_t inputF0 = ctx->fpr[0].raw;
    // The frame the original builds and leaves behind: back chain, x, then the result words.
    MemoryInline::FlatWriteRam32(sp - 32, sp);
    MemoryInline::FlatWriteRamFloat64(sp - 24, x);
    MemoryInline::FlatWriteRamFloat64(sp - 16, root);
    if (!IsExactRoot(x, root)) {
        ctx->fpr[0].d = MemoryInline::FlatReadFloat64(kOneConstantAddr);
    }
    ctx->fpr[1].d = root;
    if (VerifyEnabled()) [[unlikely]] {
        Verify(x, sp, ctx->gpr[2], ctx->gpr[13], inputF0, ctx->fpr[0].raw, ctx->fpr[1].raw);
    }
}
REGISTER_NATIVE_FUNCTION_AS(0x8041083C, MSL_sqrt_Castaway, "MSL_sqrt_Castaway");
