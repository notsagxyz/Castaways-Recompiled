#pragma once

#include "../internal.hpp"

#include <atomic>
#include <cstring>

namespace aurora::gx::fifo {

namespace detail {
extern std::atomic<bool> sAsyncDecode;
extern uint8_t* sBufferData;
extern uint32_t sBufferSize;
extern uint32_t sBufferCapacity;
extern bool sInDisplayList;
extern uint8_t* sDlBuffer;
extern uint32_t sDlSize;
extern uint32_t sDlWritePos;
} // namespace detail

void init();

// Out-of-line slow path: grows internal buffer then appends data
void write_data_grow(const void* data, uint32_t length);

inline void write_data(const void* data, const uint32_t length) {
  if (!detail::sInDisplayList)
    LIKELY {
      if (detail::sBufferSize + length <= detail::sBufferCapacity)
        LIKELY {
          std::memcpy(detail::sBufferData + detail::sBufferSize, data, length);
          detail::sBufferSize += length;
          return;
        }
      write_data_grow(data, length);
    }
  else if (detail::sDlWritePos + length <= detail::sDlSize) {
    std::memcpy(detail::sDlBuffer + detail::sDlWritePos, data, length);
    detail::sDlWritePos += length;
  }
}

inline void write_u8(const uint8_t val) {
  if (!detail::sInDisplayList)
    LIKELY {
      if (detail::sBufferSize < detail::sBufferCapacity)
        LIKELY {
          detail::sBufferData[detail::sBufferSize++] = val;
          return;
        }
      write_data_grow(&val, 1);
    }
  else if (detail::sDlWritePos < detail::sDlSize) {
    detail::sDlBuffer[detail::sDlWritePos++] = val;
  }
}

inline void write_u16(const uint16_t val) {
  const auto out = bswap(val);
  write_data(&out, sizeof(out));
}

inline void write_u32(const uint32_t val) {
  const auto out = bswap(val);
  write_data(&out, sizeof(out));
}

inline void write_u64(const uint64_t val) {
  const auto out = bswap(val);
  write_data(&out, sizeof(out));
}

inline void write_f32(const float val) {
  const auto out = bswap(val);
  write_data(&out, sizeof(out));
}

// Display list recording
void begin_display_list(uint8_t* buf, uint32_t size);
uint32_t end_display_list();
bool in_display_list();

// Drain the internal FIFO buffer through the command processor. With async decode enabled this
// first waits for the decode worker, so everything submitted before is decoded on return.
void drain();

// Asynchronous display-list decode. When enabled, GXCallDisplayList hands the pending FIFO bytes
// and the list to a worker thread instead of decoding inline; like the hardware command processor,
// the worker runs behind the CPU and every reader of decoded state calls sync() first. The caller
// must keep the list's memory unchanged until the next sync point (a GX draw sync, DrawDone or
// copy), the same contract the GPU imposes on real hardware. Must not be called while holding
// renderer_gpu_mutex(), which the worker takes per batch.
void set_async_decode(bool enabled);
inline bool async_decode_enabled() noexcept { return detail::sAsyncDecode.load(std::memory_order_acquire); }
void enqueue_display_list(const uint8_t* data, uint32_t size, bool bigEndian, bool copy = false);
void sync();
bool on_decode_worker() noexcept;

// Internal buffer inspection
const uint8_t* get_buffer_data();
uint32_t get_buffer_size();
void clear_buffer();

} // namespace aurora::gx::fifo
