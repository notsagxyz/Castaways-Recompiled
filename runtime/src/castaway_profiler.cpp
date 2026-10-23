// Castaway sampling profiler (CASTAWAY_PROFILE=1).
//
// A background thread suspends every other thread of the process about every 2 ms, records each
// one's instruction pointer and resumes it. Every 10 s the hottest addresses of that window are
// written per thread to castaway_profile.txt next to the executable as module+offset, so
// llvm-symbolizer (or the module's export table) can name them. Comparing windows and threads
// shows which code got more expensive and which thread is the bottleneck. The game's host thread
// is tagged "game".
#ifdef CASTAWAY_BUILD

#include <windows.h>
#include <tlhelp32.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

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
} // namespace

// Called on the game's host thread; starts the profiler once and tags that thread.
void Castaway_StartProfilerForCurrentThread()
{
    static const bool kEnabled = [] {
        const char* env = std::getenv("CASTAWAY_PROFILE");
        return env != nullptr && env[0] == '1';
    }();
    if (!kEnabled || g_profilerStarted.exchange(true)) {
        return;
    }
    g_gameThreadId = GetCurrentThreadId();
    std::thread(ProfilerMain).detach();
}

#endif // CASTAWAY_BUILD
