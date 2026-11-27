#ifdef _WIN32
#include <windows.h>
#endif
#include "fifo.hpp"
#include "command_processor.hpp"
#include "../internal.hpp"

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <deque>
#include <mutex>
#include <thread>
#include <vector>
#include <cstdlib>
#include <cstring>

#include "tracy/Tracy.hpp"

namespace aurora::gx::fifo {
static Module Log("aurora::gx::fifo");

namespace detail {
std::atomic<bool> sAsyncDecode{false};
uint8_t* sBufferData = nullptr;
uint32_t sBufferSize = 0;
uint32_t sBufferCapacity = 0;
bool sInDisplayList = false;
uint8_t* sDlBuffer = nullptr;
uint32_t sDlSize = 0;
uint32_t sDlWritePos = 0;
} // namespace detail

void init() {
  constexpr uint32_t initialCapacity = 64 * 1024;
  reset_cp_register_cache();
  free(detail::sBufferData);
  detail::sBufferData = static_cast<uint8_t*>(malloc(initialCapacity));
  detail::sBufferSize = 0;
  detail::sBufferCapacity = initialCapacity;
  detail::sInDisplayList = false;
  detail::sDlBuffer = nullptr;
  detail::sDlSize = 0;
  detail::sDlWritePos = 0;
}

void write_data_grow(const void* data, uint32_t length) {
  uint32_t needed = detail::sBufferSize + length;
  uint32_t newCap = std::max(detail::sBufferCapacity * 2, needed);
  detail::sBufferData = static_cast<uint8_t*>(realloc(detail::sBufferData, newCap));
  std::memcpy(detail::sBufferData + detail::sBufferSize, data, length);
  detail::sBufferSize = needed;
  detail::sBufferCapacity = newCap;
}

void begin_display_list(uint8_t* buf, uint32_t size) {
  detail::sInDisplayList = true;
  detail::sDlBuffer = buf;
  detail::sDlSize = size;
  detail::sDlWritePos = 0;
}

uint32_t end_display_list() {
  detail::sInDisplayList = false;
  uint32_t bytesWritten = detail::sDlWritePos;
  uint32_t padded = (bytesWritten + 31) & ~31u;
  while (detail::sDlWritePos < padded && detail::sDlWritePos < detail::sDlSize) {
    detail::sDlBuffer[detail::sDlWritePos++] = 0;
  }
  detail::sDlBuffer = nullptr;
  detail::sDlSize = 0;
  detail::sDlWritePos = 0;
  return padded;
}

bool in_display_list() { return detail::sInDisplayList; }

// How much of the producer's frame is spent blocked before it may decode the next batch of GX commands.
static void note_drain_wait(uint64_t nanos) noexcept {
  ZoneScopedN("FIFO drain wait");
  TracyPlot("aurora: fifoDrainWaitUs", static_cast<int64_t>(nanos / 1000));
}

namespace {
struct DecodeBatch {
  std::vector<uint8_t> pending;  // FIFO bytes written before the list, decoded first
  const uint8_t* list = nullptr; // borrowed guest memory, or ownedList.data()
  std::vector<uint8_t> ownedList;
  uint32_t listSize = 0;
  bool bigEndian = true;
};

struct DecodeWorker {
  std::mutex mutex;
  std::condition_variable workReady;
  std::condition_variable idle;
  std::deque<DecodeBatch> queue;
  std::vector<std::vector<uint8_t>> spareBuffers;
  bool busy = false;
  bool stop = false;
  std::thread thread;
};

DecodeWorker sWorker;
thread_local bool tIsDecodeWorker = false;
// Producer back-pressure: the worker may trail by this many batches before enqueue waits.
constexpr size_t kMaxQueuedBatches = 8192;
// Decoded batches hand their byte buffers back for reuse, so steady state allocates nothing.
constexpr size_t kMaxSpareBuffers = 256;
// The producer's own stock of spare buffers, refilled from the worker's pool in one lock when it
// runs out, so the copies in enqueue_display_list happen outside the lock.
thread_local std::vector<std::vector<uint8_t>> tProducerSpares;

std::vector<uint8_t> take_spare_buffer() {
  if (tProducerSpares.empty()) {
    std::lock_guard lock(sWorker.mutex);
    tProducerSpares.swap(sWorker.spareBuffers);
  }
  if (tProducerSpares.empty()) {
    return {};
  }
  std::vector<uint8_t> buffer = std::move(tProducerSpares.back());
  tProducerSpares.pop_back();
  return buffer;
}

void decode_worker_main() {
  tIsDecodeWorker = true;
  for (;;) {
    DecodeBatch batch;
    {
      std::unique_lock lock(sWorker.mutex);
      sWorker.workReady.wait(lock, [] { return sWorker.stop || !sWorker.queue.empty(); });
      if (sWorker.queue.empty()) {
        return;
      }
      batch = std::move(sWorker.queue.front());
      sWorker.queue.pop_front();
      sWorker.busy = true;
    }
    // Same ordering rule as the synchronous drain(): never decode into a frame still being sealed.
    aurora::wait_for_frame_worker_sealed();
    if (!batch.pending.empty()) {
      process(batch.pending.data(), static_cast<uint32_t>(batch.pending.size()), true);
    }
    if (batch.list != nullptr && batch.listSize != 0) {
      process(batch.list, batch.listSize, batch.bigEndian);
    }
    {
      std::lock_guard lock(sWorker.mutex);
      for (std::vector<uint8_t>* buffer : {&batch.pending, &batch.ownedList}) {
        if (buffer->capacity() != 0 && sWorker.spareBuffers.size() < kMaxSpareBuffers) {
          buffer->clear();
          sWorker.spareBuffers.push_back(std::move(*buffer));
        }
      }
      sWorker.busy = false;
      if (sWorker.queue.empty()) {
        sWorker.idle.notify_all();
      }
    }
  }
}
} // namespace

void set_async_decode(bool enabled) {
  if (enabled == detail::sAsyncDecode.load(std::memory_order_acquire)) {
    return;
  }
  if (enabled) {
    {
      std::lock_guard lock(sWorker.mutex);
      sWorker.stop = false;
    }
    sWorker.thread = std::thread(decode_worker_main);
    detail::sAsyncDecode.store(true, std::memory_order_release);
    Log.info("asynchronous display-list decode enabled");
  } else {
    sync();
    detail::sAsyncDecode.store(false, std::memory_order_release);
    {
      std::lock_guard lock(sWorker.mutex);
      sWorker.stop = true;
    }
    sWorker.workReady.notify_all();
    if (sWorker.thread.joinable()) {
      sWorker.thread.join();
    }
  }
}

bool on_decode_worker() noexcept { return tIsDecodeWorker; }


void enqueue_display_list(const uint8_t* data, uint32_t size, bool bigEndian, bool copy) {
  if (data == nullptr && detail::sBufferSize == 0) {
    return;
  }
  DecodeBatch batch;
  if (copy) {
    batch.ownedList = take_spare_buffer();
    batch.ownedList.assign(data, data + size);
    data = batch.ownedList.data();
  }
  batch.list = data;
  batch.listSize = size;
  batch.bigEndian = bigEndian;
  if (detail::sBufferSize != 0) {
    batch.pending = take_spare_buffer();
    batch.pending.assign(detail::sBufferData, detail::sBufferData + detail::sBufferSize);
    detail::sBufferSize = 0;
  }
  std::unique_lock lock(sWorker.mutex);
  if (sWorker.queue.size() >= kMaxQueuedBatches) {
    sWorker.idle.wait(lock, [] { return sWorker.queue.empty() && !sWorker.busy; });
  }
  sWorker.queue.push_back(std::move(batch));
  lock.unlock();
  sWorker.workReady.notify_one();
}

// Sync statistics for the Castaway frame-rate log: calls and time blocked.
std::atomic<uint64_t> g_syncCalls{0}, g_syncWaitNs{0};

void sync() {
  if (!detail::sAsyncDecode.load(std::memory_order_acquire) || tIsDecodeWorker) {
    return;
  }
  const auto start = std::chrono::steady_clock::now();
  {
    std::unique_lock lock(sWorker.mutex);
    sWorker.idle.wait(lock, [] { return sWorker.queue.empty() && !sWorker.busy; });
  }
  const auto waited = static_cast<uint64_t>(
      std::chrono::duration_cast<std::chrono::nanoseconds>(std::chrono::steady_clock::now() - start).count());
  g_syncCalls.fetch_add(1, std::memory_order_relaxed);
  g_syncWaitNs.fetch_add(waited, std::memory_order_relaxed);
}

void drain() {
  sync();
  // SEALED, not DONE.
  const auto waited = aurora::wait_for_frame_worker_sealed();
  if (waited.count() > 0) UNLIKELY {
    note_drain_wait(static_cast<uint64_t>(waited.count()));
  }
  if (detail::sBufferSize == 0) {
    return;
  }
  process(detail::sBufferData, detail::sBufferSize, true);
  detail::sBufferSize = 0;
}

const uint8_t* get_buffer_data() { return detail::sBufferData; }
uint32_t get_buffer_size() { return detail::sBufferSize; }
void clear_buffer() {
  detail::sBufferSize = 0;
}

} // namespace aurora::gx::fifo

extern "C" void aurora_set_async_gx_decode(bool enabled) { aurora::gx::fifo::set_async_decode(enabled); }
extern "C" void aurora_gx_sync() { aurora::gx::fifo::sync(); }
extern "C" uint64_t aurora_debug_sync_calls() { return aurora::gx::fifo::g_syncCalls.load(); }
extern "C" uint64_t aurora_debug_sync_wait_ns() { return aurora::gx::fifo::g_syncWaitNs.load(); }
