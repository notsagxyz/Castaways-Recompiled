#include "gx.hpp"
#include "__gx.h"

#include "../../gx/command_processor.hpp"
#include "../../gx/fifo.hpp"

#include <cstring>

static __GXData_struct sSavedGXData;

extern "C" {
void GXBeginDisplayList(void* list, u32 size) {
  CHECK(!aurora::gx::fifo::in_display_list(), "Display list began twice!");

  // Flush any pending dirty state before recording
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }

  // Save current shadow register state if requested
  if (__gx->dlSaveContext != 0) {
    std::memcpy(&sSavedGXData, __gx, sizeof(sSavedGXData));
  }

  __gx->inDispList = 1;

  // Redirect FIFO writes to the user-provided buffer
  aurora::gx::fifo::begin_display_list(static_cast<u8*>(list), size);
}

u32 GXEndDisplayList() {
  // Flush any pending dirty state into the display list
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }

  // End FIFO redirection and get the byte count (ROUNDUP32)
  u32 bytesWritten = aurora::gx::fifo::end_display_list();

  // Restore saved shadow register state
  if (__gx->dlSaveContext != 0) {
    std::memcpy(__gx, &sSavedGXData, sizeof(*__gx));
  }

  __gx->inDispList = 0;

  return bytesWritten;
}

void GXCallDisplayList(const void* data, u32 nbytes) {
  // Flush any pending dirty state before calling
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }

  // Flush pending primitives
  if (*reinterpret_cast<u32*>(&__gx->vNum) != 0) {
    __GXSendFlushPrim();
  }

  // Nested display-list calls add bytes instead of changing live renderer state.
  if (aurora::gx::fifo::in_display_list()) {
    aurora::gx::fifo::write_data(data, nbytes);
    return;
  }

  if (aurora::gx::fifo::async_decode_enabled()) {
    // Like the hardware command processor, decode behind the CPU; the list stays valid until the
    // next GX sync point, where fifo::sync() joins the worker.
    aurora::gx::fifo::enqueue_display_list(static_cast<const u8*>(data), nbytes, true);
    return;
  }

  // Decode the display list immediately while its borrowed resources are valid.
  aurora::gx::fifo::drain();
  aurora::gx::fifo::process(static_cast<const u8*>(data), nbytes, true);
}

// GXCallDisplayList for a host-owned buffer the caller reuses right away: the async decode path
// decodes a private copy.
void AuroraCallDisplayListTransient(const void* data, u32 nbytes) {
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }
  if (*reinterpret_cast<u32*>(&__gx->vNum) != 0) {
    __GXSendFlushPrim();
  }
  if (aurora::gx::fifo::in_display_list()) {
    aurora::gx::fifo::write_data(data, nbytes);
    return;
  }
  if (aurora::gx::fifo::async_decode_enabled()) {
    aurora::gx::fifo::enqueue_display_list(static_cast<const u8*>(data), nbytes, true, true);
    return;
  }
  aurora::gx::fifo::drain();
  aurora::gx::fifo::process(static_cast<const u8*>(data), nbytes, true);
}

// FIFO command packets (XF register loads) from a buffer the caller reuses right away. With async
// decode, GXCallDisplayList would queue them as a list borrowing that buffer until the worker gets
// to it; they are appended to the pending FIFO stream instead, which is decoded in the same order,
// before the next list. Synchronous decode and display-list recording keep GXCallDisplayList.
void AuroraWriteFifoPackets(const void* data, u32 nbytes) {
  if (!aurora::gx::fifo::async_decode_enabled() || aurora::gx::fifo::in_display_list()) {
    GXCallDisplayList(data, nbytes);
    return;
  }
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }
  if (*reinterpret_cast<u32*>(&__gx->vNum) != 0) {
    __GXSendFlushPrim();
  }
  aurora::gx::fifo::write_data(data, nbytes);
}

void GXCallDisplayListLE(const void* data, u32 nbytes) {
  // Flush any pending dirty state before calling
  if (__gx->dirtyState != 0) {
    __GXSetDirtyState();
  }

  // Flush pending primitives
  if (*reinterpret_cast<u32*>(&__gx->vNum) != 0) {
    __GXSendFlushPrim();
  }

  // Decode little-endian lists separately after finishing the normal FIFO work.
  aurora::gx::fifo::drain();

  // Process the display list through the command processor (little-endian)
  aurora::gx::fifo::process(static_cast<const u8*>(data), nbytes, false);
}
}
