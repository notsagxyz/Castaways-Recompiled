// HLE for Castaway (EA/Maxis engine) code that relies on hardware preemption.
#include "abi_bridge.h"
#include "hle_stubs.h"
#include "os/os_internal.h"
#include "fiber_manager.h"

#include <aurora/gfx.h>

#if defined(_WIN32)
#include <windows.h>
#include <psapi.h>
#endif

#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>

void DebugDumpGuestStack(std::ostream& os, const CpuContext* cpu);

namespace {
// Walks the OS active-thread list (0x800000DC, linked through OSThread+0x2FC)
// and prints each thread's state, wait queue and saved guest stack. Fibers are
// invisible to a host debugger, so this is how a stalled guest thread is found.
void DumpGuestThreads()
{
    std::cerr << "[castaway] ===== guest threads =====" << std::endl;
    constexpr uint32_t r13 = 0x805E0360u;
    std::cerr << std::hex << "[castaway] renderer: bpHit=" << +::Memory::Read8(r13 - 17089)
              << " bpArmed=" << +::Memory::Read8(r13 - 17090)
              << " watchdog=" << ::Memory::Read32(r13 - 24336)
              << " swapRetrace=" << ::Memory::Read32(r13 - 17080)
              << " lastToken=" << ::Memory::Read16(r13 - 17092)
              << " forcedCount=" << ::Memory::Read32(r13 - 17068)
              << " viRetrace=" << ::Memory::Read32(0x805DCC84u)
              << " preCB=" << ::Memory::Read32(0x805DCC58u) << std::dec << std::endl;
    uint32_t thread = ::Memory::Read32(kThreadListHeadAddr);
    for (int i = 0; thread != 0 && i < 32; ++i) {
        const uint16_t state = ::Memory::Read16(thread + kThreadStateOffset);
        std::cerr << std::hex << "[castaway] thread 0x" << thread << " state=" << state
                  << " prio=" << ::Memory::Read32(thread + kThreadPriorityOffset)
                  << " suspend=" << ::Memory::Read32(thread + kThreadSuspendOffset)
                  << " queue=0x" << ::Memory::Read32(thread + kThreadQueueOffset)
                  << " running=0x" << ::Memory::Read32(kOSRunningContextAddr) << std::dec << std::endl;
        if (Fiber::GuestFiber* fiber = Fiber::GuestFiberManager::GetFiber(thread)) {
            DebugDumpGuestStack(std::cerr, &fiber->cpuContext);
        }
        thread = ::Memory::Read32(thread + 0x2FCu);
    }
}
} // namespace

// Native high frame rate: the Options panel's choice (CASTAWAY_NATIVE_HZ overrides it for
// tests; 0 = the game's own 50 Hz). VI retraces then run kRetracesPerFrame times faster and
// the engine's retrace period follows, so EEngine::PreFrameUpdate computes
// _dt = retraces * _retracetime from the real frame time. A frame that misses
// the target only slips to the next fine retrace instead of halving the rate.
constexpr uint32_t kRetracesPerFrame = 3;

uint32_t CastawayOptions_TargetFps() noexcept;

uint32_t Castaway_NativeTargetFps()
{
    static const int32_t override = [] {
        const char* env = std::getenv("CASTAWAY_NATIVE_HZ");
        if (env == nullptr) return -1;
        const long v = std::strtol(env, nullptr, 10);
        return v >= 30 && v <= 240 ? static_cast<int32_t>(v) : 0;
    }();
    return override >= 0 ? static_cast<uint32_t>(override) : CastawayOptions_TargetFps();
}

uint32_t Castaway_NativeRetraceHz()
{
    return Castaway_NativeTargetFps() * kRetracesPerFrame;
}

namespace {
constexpr uint32_t kRetraceTimeAddr = 0x805DBEA8u; // _retracetime (f32, set by EEngine ctor)
constexpr uint32_t kTvHzAddr = 0x805DC098u;        // _tvHZ (s32)
constexpr uint32_t kViRetraceCountAddr = 0x805DCC84u;

void SyncEngineRetraceRate()
{
    static uint32_t s_appliedHz = 0;
    const uint32_t hz = Castaway_NativeRetraceHz();
    if (hz == 0) {
        if (s_appliedHz != 0) {
            // Back to the game's own PAL rate: restore what EEngine's constructor set.
            const float palPeriod = 1.0f / 50.0f;
            uint32_t palBits;
            std::memcpy(&palBits, &palPeriod, sizeof(palBits));
            ::Memory::Write32(kRetraceTimeAddr, palBits);
            ::Memory::Write32(kTvHzAddr, 50);
            s_appliedHz = 0;
        }
        return;
    }
    s_appliedHz = hz;
    const float period = 1.0f / static_cast<float>(hz);
    uint32_t bits;
    std::memcpy(&bits, &period, sizeof(bits));
    ::Memory::Write32(kRetraceTimeAddr, bits);
    ::Memory::Write32(kTvHzAddr, hz);
}
} // namespace

#ifdef __LLVM_INSTR_PROFILE_GENERATE
// PGO instrumented build: the process can end without running the exe's
// atexit handlers, so the profile is rewritten periodically while playing.
extern "C" int __llvm_profile_write_file(void);
#endif

extern "C" void func_802C5B90(CpuContext* ctx);  // the per-iteration body Idle loops on
extern std::atomic<uint64_t> g_gxDisplayListCalls;  // gx_dl.cpp
extern "C" void aurora_debug_texture_stats(uint64_t* out6);
extern "C" uint64_t aurora_debug_sync_calls();
extern "C" uint64_t aurora_debug_sync_wait_ns();

extern "C" uint32_t Castaway_TakePendingBreakPtCallback();
void Castaway_DeliverDvdCallbacks(CpuContext* ctx);

// EEngine::Idle (0x8027CAAC) is the main thread's `for (;;) body();` once the
// game thread (EApp::Main) is running. On hardware the VI/alarm interrupts
// preempt it; the fiber runtime only switches at OS calls, so a translated Idle
// spins forever while the game thread waits in VIWaitForRetrace. Each pass here
// delivers the interrupts that came due and reschedules, like __OSReschedule
// on interrupt return, then sleeps until the next retrace instead of spinning.
extern "C" void EEngine_Idle_Castaway(CpuContext* ctx)
{
    // Set CASTAWAY_THREAD_DUMP=1 to print guest threads every 10 s (stall hunting).
    static const bool kThreadDump = std::getenv("CASTAWAY_THREAD_DUMP") != nullptr;
    auto nextDump = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    auto nextRateLog = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    uint32_t lastFrames = 0;
    uint64_t lastPresented = 0;
    uint64_t lastDlCalls = 0;
    uint64_t lastTex[6] = {};
    uint64_t lastSyncCalls = 0, lastSyncNs = 0;
#ifdef __LLVM_INSTR_PROFILE_GENERATE
    auto nextProfileDump = std::chrono::steady_clock::now() + std::chrono::seconds(20);
#endif
    for (;;) {
        SyncEngineRetraceRate();
#ifdef __LLVM_INSTR_PROFILE_GENERATE
        if (std::chrono::steady_clock::now() >= nextProfileDump) {
            nextProfileDump += std::chrono::seconds(20);
            __llvm_profile_write_file();
        }
#endif
        if (Castaway_NativeRetraceHz() != 0 && std::chrono::steady_clock::now() >= nextRateLog) {
            // Temporary: game frames per second and the engine timestep.
            constexpr uint32_t r13 = 0x805E0360u;
            const uint32_t frames = ::Memory::Read32(r13 - 17600);
            const uint32_t dtBits = ::Memory::Read32(0x805DA2B0u);
            float dt;
            std::memcpy(&dt, &dtBits, sizeof(dt));
            AuroraPresentTiming timing{};
            aurora_get_present_timing(&timing);
            const uint64_t presented = timing.totalPresentCount;
            const uint64_t dlCalls = g_gxDisplayListCalls.load(std::memory_order_relaxed);
            uint64_t privateBytes = 0;
#if defined(_WIN32)
            PROCESS_MEMORY_COUNTERS_EX mem{};
            GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&mem), sizeof(mem));
            privateBytes = mem.PrivateUsage;
#endif
            std::cerr << "[castaway] dl/frame="
                      << (frames != lastFrames ? (dlCalls - lastDlCalls) / (frames - lastFrames) : 0)
                      << " draws=" << aurora_get_stats()->drawCallCount
                      << " merged=" << aurora_get_stats()->mergedDrawCallCount
                      << " privMB=" << privateBytes / (1024 * 1024) << std::endl;
            lastDlCalls = dlCalls;
            uint64_t tex[6];
            aurora_debug_texture_stats(tex);
            const uint64_t frameCount = frames != lastFrames ? frames - lastFrames : 1;
            std::cerr << "[castaway] tex/frame objHit=" << (tex[0] - lastTex[0]) / frameCount
                      << " srcHit=" << (tex[1] - lastTex[1]) / frameCount
                      << " convert=" << (tex[2] - lastTex[2]) / frameCount
                      << " evictScan=" << (tex[3] - lastTex[3]) / frameCount
                      << " srcCache=" << tex[4] << " objCache=" << tex[5] << std::endl;
            std::copy(tex, tex + 6, lastTex);
            const uint64_t syncCalls = aurora_debug_sync_calls();
            const uint64_t syncNs = aurora_debug_sync_wait_ns();
            std::cerr << "[castaway] gxsync/frame=" << (syncCalls - lastSyncCalls) / frameCount
                      << " gxsyncWait=" << (syncNs - lastSyncNs) / 20000000.0 << "%"
                      << " syncPerEntity=" << static_cast<int32_t>(::Memory::Read32(0x80540CF4u))
                      << " initSims=" << static_cast<int32_t>(::Memory::Read32(0x805DBC1Cu)) << std::endl;
            lastSyncCalls = syncCalls;
            lastSyncNs = syncNs;

            std::cerr << "[castaway] frames/2s=" << (frames - lastFrames)
                      << " presented/2s=" << (presented - lastPresented)
                      << " dt=" << dt << " d_retraces=" << ::Memory::Read32(r13 - 24756) << std::endl;
            lastFrames = frames;
            lastPresented = presented;
            nextRateLog += std::chrono::seconds(2);
        }
        func_802C5B90(ctx);
        if (kThreadDump && std::chrono::steady_clock::now() >= nextDump) {
            nextDump += std::chrono::seconds(10);
            DumpGuestThreads();
        }

        if (const uint32_t breakPtCallback = Castaway_TakePendingBreakPtCallback()) {
            // The breakpoint means the GPU consumed the frame's FIFO: the renderer then reuses
            // its DMA ring, so every queued display list must be decoded first.
            aurora_gx_sync();
            // CP breakpoint interrupt: the callback gets its own register file.
            CpuContext interrupt = *ctx;
            InvokeIndirectCpu(breakPtCallback, &interrupt);
        }

        Castaway_DeliverDvdCallbacks(ctx);
        ProcessSleepTimers(ctx);
        Audio_HLE_Poll(ctx);
        VI_HLE_PollRetrace(ctx);
        ProcessAlarmQueue(ctx, 8);

        if (::Memory::Read32(kSchedulerReschedCounterAddr) != 0) {
            ctx->gpr[3] = 0;
            SelectThread_801a9c08(ctx);
        } else {
            VI_HLE_WaitForNextRetracePoll();
        }
    }
}
PPC_NATIVE_OVERRIDE_VOID(8027CAAC, EEngine_Idle_Castaway, (CpuContext* ctx), (ctx));

extern "C" void func_8027C158(CpuContext* ctx);  // EEngine::PreFrameUpdate
extern "C" void VIWaitForRetrace_HLE_801b99ec(CpuContext* ctx);

// Frame limiter for the native rate: each game frame starts at least
// kRetracesPerFrame fine retraces after the previous one.
void Castaway_StartProfilerForCurrentThread();

namespace {
void RepairSyncPerEntityCounter();
}

extern "C" void EEngine_PreFrameUpdate_Castaway(CpuContext* ctx)
{
    Castaway_StartProfilerForCurrentThread();
    RepairSyncPerEntityCounter();
    static uint32_t lastFrameRetrace = 0;
    if (Castaway_NativeTargetFps() != 0) {
        while (::Memory::Read32(kViRetraceCountAddr) - lastFrameRetrace < kRetracesPerFrame) {
            const uint32_t self = ctx->gpr[3];
            VIWaitForRetrace_HLE_801b99ec(ctx);
            ctx->gpr[3] = self;
        }
        lastFrameRetrace = ::Memory::Read32(kViRetraceCountAddr);
    }
    func_8027C158(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x8027C158, EEngine_PreFrameUpdate_Castaway, "EEngine_PreFrameUpdate_Castaway");

// Boot straight to the language select and EA logo: the Nintendo wrist-strap
// warning (TheSimsNGCHealthWarningState) and the "Nunchuk Style game" notice
// (TheSimsWiiNunchuckRequiredState) are skipped by starting each state's own
// fade-out on its first update, exactly as a button press after the minimum
// time would; the state requests its exit transition when the fade completes.
extern "C" void func_80177AE0(CpuContext* ctx);  // TheSimsNGCHealthWarningState::Update(float)
extern "C" void func_80178068(CpuContext* ctx);  // TheSimsWiiNunchuckRequiredState::Update(float)

namespace {
float ReadGuestFloat(uint32_t addr)
{
    const uint32_t bits = ::Memory::Read32(addr);
    float value;
    std::memcpy(&value, &bits, sizeof(value));
    return value;
}

void WriteGuestFloat(uint32_t addr, float value)
{
    uint32_t bits;
    std::memcpy(&bits, &value, sizeof(bits));
    ::Memory::Write32(addr, bits);
}

// Both states keep a Fader at +36; this is the inlined Fader::StartFadeOut
// (0x8004D080) with the duration they pass, run once per state instance.
void SkipNoticeState(CpuContext* ctx, uint32_t& lastSkipped)
{
    constexpr uint32_t kFaderOffset = 36;
    constexpr uint32_t kFadeOutTimeAddr = 0x805DD5FCu;  // @48455 (r2-30404)
    constexpr uint32_t kFadeScaleAddr = 0x805DCF58u;    // @27555 (r2-32104)
    const uint32_t self = ctx->gpr[3];
    if (self == lastSkipped) {
        return;
    }
    lastSkipped = self;
    const uint32_t fader = self + kFaderOffset;
    const float duration = ReadGuestFloat(kFadeOutTimeAddr);
    WriteGuestFloat(fader + 8, duration);
    WriteGuestFloat(fader, duration);
    WriteGuestFloat(fader + 4, ReadGuestFloat(kFadeScaleAddr) / duration);
    ::Memory::Write32(fader + 12, (::Memory::Read32(fader + 12) & ~13u) | 2u);
}
} // namespace

extern "C" void TheSimsNGCHealthWarningState_Update_Castaway(CpuContext* ctx)
{
    static uint32_t s_skipped = 0;
    SkipNoticeState(ctx, s_skipped);
    func_80177AE0(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x80177AE0, TheSimsNGCHealthWarningState_Update_Castaway,
                            "TheSimsNGCHealthWarningState_Update_Castaway");

extern "C" void TheSimsWiiNunchuckRequiredState_Update_Castaway(CpuContext* ctx)
{
    static uint32_t s_skipped = 0;
    SkipNoticeState(ctx, s_skipped);
    func_80178068(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x80178068, TheSimsWiiNunchuckRequiredState_Update_Castaway,
                            "TheSimsWiiNunchuckRequiredState_Update_Castaway");

// Game bug fix: ESim::ESim and ESim::UpdateSkinChange each call SyncPerEntity(true) (renderer
// counter +1, s_nNumInitializingSims +1), but ESim::Draw calls SyncPerEntity(false) only once, and
// only when s_nNumInitializingSims reaches zero, which needs every one of those Sims to be drawn
// for a few frames. After an island change the crew left behind is never drawn, so the counter
// stays above zero and ENgcRenderer::Execute issues GXDrawDone after every display-list batch for
// the rest of the session (~1000 full GPU syncs per frame). The per-entity sync only matters for
// the handful of frames a skin change takes, so a counter held above CasScene's own (paired)
// share for longer than kSyncPerEntityMaxFrames is treated as leaked and put back.
namespace {
constexpr uint32_t kSyncPerEntityCounterAddr = 0x80540CF4u;   // ENgcRenderer +17764 (_ngcRenderer)
constexpr uint32_t kSyncPerEntityMaxFrames = 60;
int32_t s_casSceneDepth = 0;
uint32_t s_syncPerEntityHeldFrames = 0;

void RepairSyncPerEntityCounter()
{
    const auto counter = static_cast<int32_t>(::Memory::Read32(kSyncPerEntityCounterAddr));
    const int32_t expected = s_casSceneDepth > 0 ? s_casSceneDepth : 0;
    if (counter < expected) {
        // The game's own late SyncPerEntity(false) landed after a reset below.
        ::Memory::Write32(kSyncPerEntityCounterAddr, static_cast<uint32_t>(expected));
        s_syncPerEntityHeldFrames = 0;
        return;
    }
    if (counter == expected) {
        s_syncPerEntityHeldFrames = 0;
        return;
    }
    if (++s_syncPerEntityHeldFrames > kSyncPerEntityMaxFrames) {
        ::Memory::Write32(kSyncPerEntityCounterAddr, static_cast<uint32_t>(expected));
        s_syncPerEntityHeldFrames = 0;
    }
}
} // namespace

extern "C" void func_800300EC(CpuContext* ctx);  // CasScene::CasScene()
extern "C" void func_8003028C(CpuContext* ctx);  // CasScene::~CasScene()

extern "C" void CasScene_Ctor_Castaway(CpuContext* ctx)
{
    ++s_casSceneDepth;
    func_800300EC(ctx);
}
REGISTER_NATIVE_FUNCTION_AS(0x800300EC, CasScene_Ctor_Castaway, "CasScene_Ctor_Castaway");

extern "C" void CasScene_Dtor_Castaway(CpuContext* ctx)
{
    func_8003028C(ctx);
    if (s_casSceneDepth > 0) {
        --s_casSceneDepth;
    }
}
REGISTER_NATIVE_FUNCTION_AS(0x8003028C, CasScene_Dtor_Castaway, "CasScene_Dtor_Castaway");
