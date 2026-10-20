#include "audio_backend.h"

#include "runtime_log.h"

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <iostream>

#include <SDL3/SDL_init.h>

AudioBackend& AudioBackend::Instance() {
    static AudioBackend instance;
    return instance;
}

float AudioBackend::EffectiveGainLocked() const {
    return m_muted ? 0.0f : m_masterVolume;
}

void AudioBackend::ApplyGainLocked() {
    if (m_stream && !SDL_SetAudioStreamGain(m_stream, EffectiveGainLocked())) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_SetAudioStreamGain failed: " << SDL_GetError() << std::endl;
    }
}

void AudioBackend::SetMasterVolume(float volume) {
    std::lock_guard<std::mutex> lock(m_mutex);
    m_masterVolume = std::clamp(volume, 0.0f, 1.0f);
    ApplyGainLocked();
}

void AudioBackend::SetMuted(bool muted) {
    std::lock_guard<std::mutex> lock(m_mutex);
    m_muted = muted;
    ApplyGainLocked();
}

bool AudioBackend::EnsureInitializedLocked(uint32_t sampleRate, uint32_t channels) {
    if (m_initialized && m_sampleRate == sampleRate && m_channels == channels) {
        return true;
    }

    if (m_stream) {
        SDL_DestroyAudioStream(m_stream);
        m_stream = nullptr;
    }

    if (!SDL_InitSubSystem(SDL_INIT_AUDIO)) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_InitSubSystem(SDL_INIT_AUDIO) failed: " << SDL_GetError() << std::endl;
        return false;
    }

    SDL_AudioSpec spec{};
    spec.format = SDL_AUDIO_S16LE;
    spec.channels = static_cast<int>(channels);
    spec.freq = static_cast<int>(sampleRate);

    SDL_AudioStream* stream = SDL_OpenAudioDeviceStream(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, nullptr, nullptr);
    if (!stream) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_OpenAudioDeviceStream failed: " << SDL_GetError() << std::endl;
        return false;
    }

    if (!SDL_ResumeAudioStreamDevice(stream)) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_ResumeAudioStreamDevice failed: " << SDL_GetError() << std::endl;
        SDL_DestroyAudioStream(stream);
        return false;
    }

    if (!SDL_SetAudioStreamGain(stream, EffectiveGainLocked())) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_SetAudioStreamGain failed: " << SDL_GetError() << std::endl;
        SDL_DestroyAudioStream(stream);
        return false;
    }

    {
        std::lock_guard<std::mutex> ringLock(m_ringMutex);
        // Same 120 ms budget the SDL queue used to have.
        m_ring.assign((static_cast<size_t>(sampleRate) * channels * 120u) / 1000u, 0);
        m_ringHead = 0;
        m_ringCount = 0;
    }
    if (!SDL_SetAudioStreamGetCallback(stream, &AudioBackend::GetCallback, this)) {
        RT_LOG(RT_TAG_AUDIO) << "SDL_SetAudioStreamGetCallback failed: " << SDL_GetError() << std::endl;
    }

    m_stream = stream;
    m_spec = spec;
    m_sampleRate = sampleRate;
    m_channels = channels;
    m_initialized = true;
    return true;
}

bool AudioBackend::Init(uint32_t sampleRate, uint32_t channels) {
    std::lock_guard<std::mutex> lock(m_mutex);
    return EnsureInitializedLocked(sampleRate, channels);
}

void AudioBackend::Shutdown() {
    std::lock_guard<std::mutex> lock(m_mutex);
    if (m_stream) {
        SDL_DestroyAudioStream(m_stream);
        m_stream = nullptr;
    }
    if (m_initialized) {
        SDL_QuitSubSystem(SDL_INIT_AUDIO);
    }
    m_initialized = false;
    m_sampleRate = 0;
    m_channels = 0;
    m_reportedDroppedBlock = false;
    m_convertBuffer.clear();
}

bool AudioBackend::AppendToRing(const int16_t* samples, size_t sampleCount) {
    std::lock_guard<std::mutex> ringLock(m_ringMutex);
    const size_t capacity = m_ring.size();
    if (capacity == 0 || m_ringCount + sampleCount > capacity) {
        // Match Dolphin's FIFO overflow behaviour: keep the continuous audio
        // already queued and discard the new block.
        if (!m_reportedDroppedBlock) {
            m_reportedDroppedBlock = true;
            RT_LOG(RT_TAG_AUDIO) << "output ring full (" << m_ringCount << "/" << capacity
                      << " samples); dropping blocks to preserve continuity" << std::endl;
        }
        return false;
    }
    size_t tail = (m_ringHead + m_ringCount) % capacity;
    for (size_t i = 0; i < sampleCount; ++i) {
        m_ring[tail] = samples[i];
        tail = (tail + 1 == capacity) ? 0 : tail + 1;
    }
    m_ringCount += sampleCount;
    return true;
}

void SDLCALL AudioBackend::GetCallback(void* userdata, SDL_AudioStream* stream, int additionalAmount, int) {
    auto* self = static_cast<AudioBackend*>(userdata);
    if (additionalAmount <= 0) {
        return;
    }
    thread_local std::vector<int16_t> scratch;
    size_t take = 0;
    {
        std::lock_guard<std::mutex> ringLock(self->m_ringMutex);
        const size_t capacity = self->m_ring.size();
        take = std::min(self->m_ringCount, static_cast<size_t>(additionalAmount) / sizeof(int16_t));
        if (take == 0 || capacity == 0) {
            return;
        }
        scratch.resize(take);
        for (size_t i = 0; i < take; ++i) {
            scratch[i] = self->m_ring[self->m_ringHead];
            self->m_ringHead = (self->m_ringHead + 1 == capacity) ? 0 : self->m_ringHead + 1;
        }
        self->m_ringCount -= take;
    }
    SDL_PutAudioStreamData(stream, scratch.data(), static_cast<int>(take * sizeof(int16_t)));
}

bool AudioBackend::PushWiiAiSamplesBE16(const uint8_t* data, size_t bytes) {
    if (!data || bytes == 0) {
        return false;
    }

    std::lock_guard<std::mutex> lock(m_mutex);
    if (!m_initialized || !m_stream) {
        return false;
    }

    const size_t sampleCount = bytes / sizeof(int16_t);
    if (sampleCount == 0) {
        return false;
    }

    if (m_convertBuffer.size() < sampleCount) {
        m_convertBuffer.resize(sampleCount);
    }

    const size_t frameCount = sampleCount / 2;
    for (size_t frame = 0; frame < frameCount; ++frame) {
        const size_t rightOffset = frame * 4;
        const size_t leftOffset = rightOffset + 2;
        const uint16_t right = static_cast<uint16_t>(data[rightOffset]) << 8 |
                               static_cast<uint16_t>(data[rightOffset + 1]);
        const uint16_t left = static_cast<uint16_t>(data[leftOffset]) << 8 |
                              static_cast<uint16_t>(data[leftOffset + 1]);
        m_convertBuffer[frame * 2] = static_cast<int16_t>(left);
        m_convertBuffer[frame * 2 + 1] = static_cast<int16_t>(right);
    }

    AppendToRing(m_convertBuffer.data(), frameCount * 2);
    return true;
}

bool AudioBackend::PushSamplesLE16(const int16_t* samples, size_t sampleCount) {
    if (!samples || sampleCount == 0) {
        return false;
    }

    std::lock_guard<std::mutex> lock(m_mutex);
    if (!m_initialized || !m_stream) {
        return false;
    }

    AppendToRing(samples, sampleCount);
    return true;
}
