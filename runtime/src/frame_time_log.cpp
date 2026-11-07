// Frame time log (CASTAWAY_FRAMETIME_LOG=1, or =<path> for another file than frametimes.csv).
//
// VI_HLE_PresentFrame calls Castaway_RecordFrameTime once per game frame, after the frame is sealed
// and paced. Each call records one CSV row: milliseconds since the first frame, the interval since
// the previous frame, the frame's draw count, the island's rain level (-1 before the weather
// manager exists), and the running totals of created pipelines and texture conversions, which tell
// whether a slow frame waited for a new pipeline or converted textures. Rain changes the frame
// rate, so benchmarks compare samples of the same weather.
// The game thread only stores the row in a ring buffer; a writer thread formats and writes the rows
// every 250 ms (a blocked disk write on the game thread once showed up as a 277 ms hitch). Rows are
// written while the game runs because benchmark scripts kill the process. If the writer falls a
// whole ring behind, rows are dropped and the count is written as a "# dropped" line.
// projects/castaway/frametimes.py turns the file into average FPS, 1% low and worst frame.
//
// The time and index of the last presented frame are kept even with the log off, for the hitch
// tracer (castaway_profiler.cpp); data row N of frametimes.csv is frame N.

#include "memory.h"

#include <aurora/gfx.h>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>

extern "C" void aurora_debug_texture_stats(uint64_t* out6);

namespace {
using Clock = std::chrono::steady_clock;

std::atomic<int64_t> g_lastFrameNanos{0};
std::atomic<uint32_t> g_frameIndex{0};

// Globs::pWeatherManager (.sbss) and WeatherManager::GetRainLevel's field, from the decomp.
constexpr uint32_t kWeatherManagerPtr = 0x805DB8D4u;
constexpr uint32_t kRainLevelOffset = 0x9Cu;

struct FrameRow {
    double tMs;
    double dtMs;
    uint32_t draws;
    int32_t rain;
    uint32_t pipelines;
    uint64_t textureConversions;
};

// Single producer (game thread), single consumer (writer thread).
constexpr uint32_t kRingSize = 1u << 14;
FrameRow g_ring[kRingSize];
std::atomic<uint32_t> g_written{0};
std::atomic<uint32_t> g_consumed{0};

int32_t RainLevel() noexcept
{
    uint32_t manager = 0;
    uint32_t level = 0;
    if (!Memory::TryRead32(kWeatherManagerPtr, manager) || manager < 0x80000000u ||
        !Memory::TryRead32(manager + kRainLevelOffset, level)) {
        return -1;
    }
    return static_cast<int32_t>(level);
}

void WriterMain(FILE* out)
{
    for (;;) {
        std::this_thread::sleep_for(std::chrono::milliseconds(250));
        const uint32_t written = g_written.load(std::memory_order_acquire);
        uint32_t consumed = g_consumed.load(std::memory_order_relaxed);
        if (written - consumed > kRingSize) {
            std::fprintf(out, "# dropped %u rows\n", written - consumed - kRingSize);
            consumed = written - kRingSize;
        }
        for (; consumed != written; ++consumed) {
            const FrameRow& row = g_ring[consumed % kRingSize];
            std::fprintf(out, "%.3f,%.3f,%u,%d,%u,%llu\n", row.tMs, row.dtMs, row.draws, row.rain, row.pipelines,
                         static_cast<unsigned long long>(row.textureConversions));
        }
        g_consumed.store(consumed, std::memory_order_release);
        std::fflush(out);
    }
}

bool StartFrameTimeLog()
{
    const char* env = std::getenv("CASTAWAY_FRAMETIME_LOG");
    if (env == nullptr || env[0] == '\0' || std::strcmp(env, "0") == 0) {
        return false;
    }
    FILE* out = std::fopen(std::strcmp(env, "1") == 0 ? "frametimes.csv" : env, "w");
    if (out == nullptr) {
        return false;
    }
    std::fputs("t_ms,dt_ms,draws,rain,pipelines,tex_converts\n", out);
    std::thread(WriterMain, out).detach();
    return true;
}

double Milliseconds(Clock::duration d)
{
    return std::chrono::duration<double, std::milli>(d).count();
}
} // namespace

int64_t Castaway_LastFrameNanos() noexcept
{
    return g_lastFrameNanos.load(std::memory_order_relaxed);
}

uint32_t Castaway_FrameIndex() noexcept
{
    return g_frameIndex.load(std::memory_order_relaxed);
}

void Castaway_RecordFrameTime() noexcept
{
    const Clock::time_point now = Clock::now();
    static bool firstFrame = true;
    if (!firstFrame) {
        g_frameIndex.fetch_add(1, std::memory_order_relaxed);
    }
    firstFrame = false;
    g_lastFrameNanos.store(std::chrono::duration_cast<std::chrono::nanoseconds>(now.time_since_epoch()).count(),
                           std::memory_order_relaxed);

    static const bool enabled = StartFrameTimeLog();
    if (!enabled) {
        return;
    }
    static Clock::time_point first{};
    static Clock::time_point last{};
    if (first == Clock::time_point{}) {
        first = last = now;
        return;
    }
    const AuroraStats* stats = aurora_get_stats();
    uint64_t tex[6];
    aurora_debug_texture_stats(tex);
    const uint32_t index = g_written.load(std::memory_order_relaxed);
    g_ring[index % kRingSize] = FrameRow{Milliseconds(now - first), Milliseconds(now - last), stats->drawCallCount,
                                         RainLevel(), stats->createdPipelines, tex[2]};
    g_written.store(index + 1, std::memory_order_release);
    last = now;
}
