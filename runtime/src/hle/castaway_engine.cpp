// HLE for Castaway (EA/Maxis engine) code that relies on hardware preemption.
#include "hle_stubs.h"
#include "os/os_internal.h"
#include "fiber_manager.h"

#include <chrono>
#include <cstdlib>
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

extern "C" void func_802C5B90(CpuContext* ctx);  // the per-iteration body Idle loops on
extern "C" uint32_t Castaway_TakePendingBreakPtCallback();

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
    for (;;) {
        func_802C5B90(ctx);
        if (kThreadDump && std::chrono::steady_clock::now() >= nextDump) {
            nextDump += std::chrono::seconds(10);
            DumpGuestThreads();
        }

        if (const uint32_t breakPtCallback = Castaway_TakePendingBreakPtCallback()) {
            // CP breakpoint interrupt: the callback gets its own register file.
            CpuContext interrupt = *ctx;
            InvokeIndirectCpu(breakPtCallback, &interrupt);
        }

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
