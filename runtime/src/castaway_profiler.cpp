// Castaway sampling profiler (CASTAWAY_PROFILE=1).
//
// A background thread suspends every other thread of the process about every 2 ms, records each
// one's instruction pointer and resumes it. Every 10 s the hottest addresses of that window are
// written per thread to castaway_profile.txt next to the executable as module+offset, so
// llvm-symbolizer (or the module's export table) can name them. Comparing windows and threads
// shows which code got more expensive and which thread is the bottleneck. The game's host thread
// is tagged "game".
//
// Hitch tracer (CASTAWAY_HITCH_TRACE=1, or =<ms> for another threshold than 50 ms).
//
// A watchdog thread checks every 2 ms how long the game thread has been in the current frame (since
// the last VI present). Past the threshold it samples the game thread's call stack every 10 ms until
// the frame ends and appends the stacks to castaway_hitches.txt, innermost frame first, as
// module+offset lines like the profiler's. The header gives the frame index, which is the data row
// of frametimes.csv. Stacks are unwound with the x64 unwind tables inside the bounds of the stack
// the thread is on (its current fiber's), and nothing is allocated while the thread is suspended.
//
// Both tools use Win32 thread suspension and x64 unwind tables, so they exist on Windows only;
// elsewhere starting them does nothing.

#if defined(_WIN32)

#include <windows.h>
#include <tlhelp32.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

int64_t Castaway_LastFrameNanos() noexcept;
uint32_t Castaway_FrameIndex() noexcept;

namespace {
std::atomic<bool> g_profilerStarted{false};
DWORD g_gameThreadId = 0;

struct SampledThread {
    HANDLE handle = nullptr;
    std::unordered_map<uintptr_t, uint32_t> histogram;
    uint32_t total = 0;
};

void RefreshThreads(std::unordered_map<DWORD, SampledThread>& threads)
{
    const DWORD self = GetCurrentThreadId();
    const DWORD pid = GetCurrentProcessId();
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    if (snapshot == INVALID_HANDLE_VALUE) {
        return;
    }
    THREADENTRY32 entry{};
    entry.dwSize = sizeof(entry);
    for (BOOL ok = Thread32First(snapshot, &entry); ok; ok = Thread32Next(snapshot, &entry)) {
        if (entry.th32OwnerProcessID != pid || entry.th32ThreadID == self ||
            threads.count(entry.th32ThreadID) != 0) {
            continue;
        }
        HANDLE handle = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                                   FALSE, entry.th32ThreadID);
        if (handle != nullptr) {
            threads[entry.th32ThreadID].handle = handle;
        }
    }
    CloseHandle(snapshot);
}

void WriteAddress(FILE* out, uint32_t count, uintptr_t rip)
{
    HMODULE module = nullptr;
    char moduleName[MAX_PATH] = "?";
    uintptr_t moduleBase = 0;
    if (GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                           reinterpret_cast<LPCSTR>(rip), &module) &&
        module != nullptr) {
        moduleBase = reinterpret_cast<uintptr_t>(module);
        char path[MAX_PATH];
        if (GetModuleFileNameA(module, path, MAX_PATH) != 0) {
            const char* base = path;
            for (const char* c = path; *c; ++c) {
                if (*c == '\\' || *c == '/') base = c + 1;
            }
            std::snprintf(moduleName, sizeof(moduleName), "%s", base);
        }
    }
    std::fprintf(out, "%u %s+0x%llx\n", count, moduleName, static_cast<unsigned long long>(rip - moduleBase));
}

void ProfilerMain()
{
    FILE* out = std::fopen("castaway_profile.txt", "w");
    if (out == nullptr) {
        return;
    }
    std::unordered_map<DWORD, SampledThread> threads;
    uint32_t window = 0;
    auto nextDump = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    timeBeginPeriod(1);
    RefreshThreads(threads);
    for (;;) {
        Sleep(2);
        for (auto& [tid, thread] : threads) {
            if (SuspendThread(thread.handle) == static_cast<DWORD>(-1)) {
                continue;
            }
            CONTEXT context{};
            context.ContextFlags = CONTEXT_CONTROL;
            if (GetThreadContext(thread.handle, &context)) {
                ++thread.histogram[context.Rip];
                ++thread.total;
            }
            ResumeThread(thread.handle);
        }
        if (std::chrono::steady_clock::now() < nextDump) {
            continue;
        }
        nextDump += std::chrono::seconds(10);
        std::fprintf(out, "=== WINDOW %u\n", window++);
        for (auto& [tid, thread] : threads) {
            if (thread.total == 0) {
                continue;
            }
            std::vector<std::pair<uintptr_t, uint32_t>> rows(thread.histogram.begin(), thread.histogram.end());
            std::sort(rows.begin(), rows.end(), [](const auto& a, const auto& b) { return a.second > b.second; });
            std::fprintf(out, "--- THREAD %lu%s samples=%u distinct=%zu\n", tid,
                         tid == g_gameThreadId ? " game" : "", thread.total, rows.size());
            const size_t limit = tid == g_gameThreadId ? rows.size() : 60;  // full detail for the game
            for (size_t i = 0; i < rows.size() && i < limit; ++i) {
                WriteAddress(out, rows[i].second, rows[i].first);
            }
            thread.histogram.clear();
            thread.total = 0;
        }
        std::fflush(out);
        RefreshThreads(threads);
    }
}
// NtQueryInformationThread's ThreadBasicInformation (class 0): only the TEB address is used.
struct ThreadBasicInformation {
    LONG exitStatus;
    PVOID tebBaseAddress;
    PVOID clientId[2];
    ULONG_PTR affinityMask;
    LONG priority;
    LONG basePriority;
};
using NtQueryInformationThreadFn = LONG(NTAPI*)(HANDLE, ULONG, PVOID, ULONG, PULONG);

// Walks the suspended thread's stack; returns the number of return addresses stored.
int CaptureStack(HANDLE thread, const NT_TIB* tib, uintptr_t* frames, int maxFrames)
{
    if (SuspendThread(thread) == static_cast<DWORD>(-1)) {
        return 0;
    }
    int count = 0;
    CONTEXT context{};
    context.ContextFlags = CONTEXT_FULL;
    if (GetThreadContext(thread, &context)) {
        // SwitchToFiber keeps the TEB's stack bounds on the running fiber's stack.
        const auto stackLow = reinterpret_cast<DWORD64>(tib->StackLimit);
        const auto stackHigh = reinterpret_cast<DWORD64>(tib->StackBase);
        while (count < maxFrames && context.Rip != 0 && context.Rsp >= stackLow && context.Rsp + 8 <= stackHigh) {
            frames[count++] = context.Rip;
            DWORD64 imageBase = 0;
            PRUNTIME_FUNCTION function = RtlLookupFunctionEntry(context.Rip, &imageBase, nullptr);
            if (function == nullptr) {
                if (count > 1) {
                    break;  // only the innermost frame may be a leaf without unwind data
                }
                context.Rip = *reinterpret_cast<const DWORD64*>(context.Rsp);
                context.Rsp += 8;
                continue;
            }
            PVOID handlerData = nullptr;
            DWORD64 establisherFrame = 0;
            RtlVirtualUnwind(UNW_FLAG_NHANDLER, imageBase, context.Rip, function, &context, &handlerData,
                             &establisherFrame, nullptr);
        }
    }
    ResumeThread(thread);
    return count;
}

void HitchTracerMain(HANDLE gameThread, int64_t thresholdNanos)
{
    auto query = reinterpret_cast<NtQueryInformationThreadFn>(
        reinterpret_cast<void*>(GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationThread")));
    ThreadBasicInformation info{};
    FILE* out = std::fopen("castaway_hitches.txt", "w");
    if (query == nullptr || query(gameThread, 0, &info, sizeof(info), nullptr) != 0 || out == nullptr) {
        if (out != nullptr) {
            std::fclose(out);
        }
        return;
    }
    const auto* tib = static_cast<const NT_TIB*>(info.tebBaseAddress);
    timeBeginPeriod(1);
    constexpr int kMaxFrames = 64;
    uintptr_t frames[kMaxFrames];
    uint32_t tracedFrame = ~0u;
    auto nextSample = std::chrono::steady_clock::now();
    for (;;) {
        Sleep(2);
        const int64_t frameStart = Castaway_LastFrameNanos();
        const uint32_t frameIndex = Castaway_FrameIndex() + 1;  // the frame still in progress
        const auto now = std::chrono::steady_clock::now();
        const int64_t elapsed = std::chrono::duration_cast<std::chrono::nanoseconds>(now.time_since_epoch()).count() -
                                frameStart;
        if (frameStart == 0 || elapsed < thresholdNanos || now < nextSample) {
            if (tracedFrame != ~0u && frameIndex != tracedFrame) {
                std::fflush(out);
                tracedFrame = ~0u;
            }
            continue;
        }
        if (frameIndex != tracedFrame) {
            tracedFrame = frameIndex;
            std::fprintf(out, "=== HITCH frame=%u\n", frameIndex);
        }
        nextSample = now + std::chrono::milliseconds(10);
        const int count = CaptureStack(gameThread, tib, frames, kMaxFrames);
        std::fprintf(out, "--- SAMPLE at_ms=%.1f frames=%d\n", static_cast<double>(elapsed) / 1e6, count);
        for (int i = 0; i < count; ++i) {
            WriteAddress(out, 1, frames[i]);
        }
    }
}
} // namespace

// Called on the game's host thread; starts the profiler and the hitch tracer once (each only when
// its variable is set) and tags that thread.
void Castaway_StartProfilerForCurrentThread()
{
    static const bool kProfile = [] {
        const char* env = std::getenv("CASTAWAY_PROFILE");
        return env != nullptr && env[0] == '1';
    }();
    static const int64_t kHitchThresholdNanos = [] {
        const char* env = std::getenv("CASTAWAY_HITCH_TRACE");
        if (env == nullptr || env[0] == '\0' || std::strcmp(env, "0") == 0) {
            return int64_t{0};
        }
        const long ms = std::strcmp(env, "1") == 0 ? 50 : std::strtol(env, nullptr, 10);
        return static_cast<int64_t>(ms > 0 ? ms : 50) * 1000000;
    }();
    if ((!kProfile && kHitchThresholdNanos == 0) || g_profilerStarted.exchange(true)) {
        return;
    }
    g_gameThreadId = GetCurrentThreadId();
    if (kProfile) {
        std::thread(ProfilerMain).detach();
    }
    if (kHitchThresholdNanos != 0) {
        HANDLE self = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, FALSE,
                                 g_gameThreadId);
        if (self != nullptr) {
            std::thread(HitchTracerMain, self, kHitchThresholdNanos).detach();
        }
    }
}

#else

void Castaway_StartProfilerForCurrentThread() {}

#endif
