// Flutto Labs: single-owner HEVC playback on the video host thread.
#define NOMINMAX
#include <windows.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <emmintrin.h>
#include <libde265/de265.h>
#include <memory>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <vector>
#include <wrl/client.h>
#include <xaudio2.h>
using Microsoft::WRL::ComPtr;
using Clock = std::chrono::steady_clock;
constexpr double ticks = 10000000.;
constexpr DWORD video = DWORD(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
constexpr DWORD audio = DWORD(MF_SOURCE_READER_FIRST_AUDIO_STREAM);

struct Metadata {
    double duration;
    UINT32 width, height, hasAudio;
};

static void check(HRESULT hr) {
    if (FAILED(hr))
        throw hr;
}
static void decodeCheck(de265_error err) {
    if (!de265_isOK(err))
        throw E_FAIL;
}
static void seekTo(IMFSourceReader *reader, double pos) {
    PROPVARIANT v{};
    v.vt = VT_I8;
    v.hVal.QuadPart = static_cast<LONGLONG>(pos * ticks);
    check(reader->SetCurrentPosition(GUID_NULL, v));
}
static ComPtr<IMFSourceReader> stream(const wchar_t *path, DWORD index) {
    ComPtr<IMFSourceReader> reader;
    check(MFCreateSourceReaderFromURL(path, nullptr, &reader));
    check(reader->SetStreamSelection(DWORD(MF_SOURCE_READER_ALL_STREAMS), FALSE));
    check(reader->SetStreamSelection(index, TRUE));
    return reader;
}
struct Data {
    ComPtr<IMFMediaBuffer> buffer;
    BYTE *ptr{};
    DWORD len{};
    explicit Data(IMFSample *sample) {
        check(sample->ConvertToContiguousBuffer(&buffer));
        check(buffer->Lock(&ptr, nullptr, &len));
    }
    ~Data() { buffer->Unlock(); }
};

// XAudio2 holds the submitted PCM pointers until the corresponding buffers drain.
struct Sound {
    ComPtr<IMFSourceReader> reader;
    ComPtr<IXAudio2> engine;
    IXAudio2MasteringVoice *master{};
    IXAudio2SourceVoice *voice{};
    std::vector<BYTE> pcm[16];
    unsigned next{};
    DWORD bytesPerSec{}, align{};
    bool eof{};
    ~Sound() {
        if (voice)
            voice->DestroyVoice();
        if (master)
            master->DestroyVoice();
    }
    void open(const wchar_t *path) {
        reader = stream(path, audio);
        ComPtr<IMFMediaType> type;
        check(MFCreateMediaType(&type));
        check(type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio));
        check(type->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_PCM));
        check(reader->SetCurrentMediaType(audio, nullptr, type.Get()));
        check(reader->GetCurrentMediaType(audio, &type));
        check(XAudio2Create(&engine));
        check(engine->CreateMasteringVoice(&master));
        WAVEFORMATEX *fmt{};
        UINT32 size{};
        check(MFCreateWaveFormatExFromMFMediaType(type.Get(), &fmt, &size));
        bytesPerSec = fmt->nAvgBytesPerSec;
        align = fmt->nBlockAlign;
        HRESULT hr = engine->CreateSourceVoice(&voice, fmt, 0, 4.f);
        CoTaskMemFree(fmt);
        check(hr);
        if (!bytesPerSec || !align)
            throw E_FAIL;
    }
    void reset(double pos) {
        check(voice->Stop());
        check(voice->FlushSourceBuffers());
        seekTo(reader.Get(), pos);
        eof = false;
    }
    void pump(double pos) {
        for (int tries = 0; !eof && tries < 32; ++tries) {
            XAUDIO2_VOICE_STATE state{};
            voice->GetState(&state, XAUDIO2_VOICE_NOSAMPLESPLAYED);
            if (state.BuffersQueued >= 8)
                break;
            DWORD flags{};
            LONGLONG ts{};
            ComPtr<IMFSample> sample;
            check(reader->ReadSample(audio, 0, nullptr, &flags, &ts, &sample));
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM)
                eof = true;
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED)
                throw MF_E_INVALIDMEDIATYPE;
            if (!sample)
                continue;
            Data data(sample.Get());
            // Drop audio preceding an accurate seek or a late first buffer.
            double late = pos - ts / ticks;
            DWORD skip = 0;
            if (!state.BuffersQueued && late > 0) {
                if (late * bytesPerSec >= data.len)
                    continue;
                skip = DWORD(late * bytesPerSec) / align * align;
            }
            auto &storage = pcm[next++ % 16];
            storage.assign(data.ptr + skip, data.ptr + data.len);
            XAUDIO2_BUFFER b{};
            b.AudioBytes = DWORD(storage.size());
            b.pAudioData = storage.data();
            check(voice->SubmitSourceBuffer(&b));
        }
    }
};

struct Player {
    ComPtr<IMFSourceReader> reader;
    std::unique_ptr<Sound> sound;
    de265_decoder_context *ctx{};
    Metadata meta{};
    Clock::time_point anchor{};
    double origin{}, offset{}, step = 1. / 30, speed = 1., volume = 1., last = -1;
    bool playing{}, mute{}, flushed{}, done{}, still = true;
    ~Player() {
        if (ctx)
            de265_free_decoder(ctx);
    }
    bool open(const wchar_t *path) {
        reader = stream(path, video);
        ComPtr<IMFMediaType> type;
        check(reader->GetNativeMediaType(video, 0, &type));
        GUID subtype{};
        check(type->GetGUID(MF_MT_SUBTYPE, &subtype));
        if (subtype != MFVideoFormat_HEVC)
            return false;
        check(reader->SetCurrentMediaType(video, nullptr, type.Get()));
        check(MFGetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, &meta.width, &meta.height));
        if (!meta.width || !meta.height || meta.width > 8192 || meta.height > 8192 ||
            meta.width * meta.height > 34000000)
            throw E_INVALIDARG;
        UINT32 num{}, den{};
        if (SUCCEEDED(MFGetAttributeRatio(type.Get(), MF_MT_FRAME_RATE, &num, &den)) && num && den)
            step = double(den) / num;
        PROPVARIANT v{};
        if (SUCCEEDED(reader->GetPresentationAttribute(DWORD(MF_SOURCE_READER_MEDIASOURCE),
                                                       MF_PD_DURATION, &v))) {
            if (v.vt == VT_UI8)
                meta.duration = v.uhVal.QuadPart / ticks;
            PropVariantClear(&v);
        }
        ctx = de265_new_decoder();
        if (!ctx)
            throw E_OUTOFMEMORY;
        decodeCheck(de265_start_worker_threads(ctx, 4));
        ComPtr<IMFMediaType> audioType;
        if (SUCCEEDED(reader->GetNativeMediaType(audio, 0, &audioType))) {
            try {
                sound = std::make_unique<Sound>();
                sound->open(path);
                meta.hasAudio = 1;
            } catch (HRESULT) {
                sound.reset();
            }
        }
        auto first = picture();
        if (!first)
            throw MF_E_INVALIDMEDIATYPE;
        // HEVC coded size can include padding cropped from the visible frame.
        origin = de265_get_image_PTS(first) / ticks;
        meta.width = de265_get_image_width(first, 0);
        meta.height = de265_get_image_height(first, 0);
        if (!meta.width || !meta.height || meta.width > 8192 || meta.height > 8192 ||
            meta.width * meta.height > 34000000)
            throw E_INVALIDARG;
        return true;
    }
    const de265_image *picture() {
        auto deadline = Clock::now() + std::chrono::seconds(5);
        while (Clock::now() < deadline) {
            if (auto img = de265_peek_next_picture(ctx))
                return img;
            int more = 0;
            auto e = de265_decode(ctx, &more);
            if (e != DE265_ERROR_WAITING_FOR_INPUT_DATA) {
                decodeCheck(e);
                if (more)
                    continue;
                if (auto img = de265_peek_next_picture(ctx))
                    return img;
            }
            if (flushed)
                return nullptr;
            DWORD flags{};
            LONGLONG ts{};
            ComPtr<IMFSample> sample;
            check(reader->ReadSample(video, 0, nullptr, &flags, &ts, &sample));
            if (sample) {
                Data data(sample.Get());
                if (data.len > INT_MAX)
                    throw E_INVALIDARG;
                decodeCheck(de265_push_data(ctx, data.ptr, int(data.len), ts, nullptr));
                // Mark the NAL boundary only. Flushing each frame would emit
                // B-frames in decoding order instead of presentation order.
                de265_push_end_of_NAL(ctx);
            }
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM) {
                decodeCheck(de265_flush_data(ctx));
                flushed = true;
            }
        }
        throw HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    }
    double position() const {
        double t = offset;
        if (playing)
            t += std::chrono::duration<double>(Clock::now() - anchor).count() * speed;
        return meta.duration > 0 ? std::min(t, meta.duration) : t;
    }
    void seek(double pos) {
        offset = std::max(0., pos);
        if (meta.duration > 0)
            offset = std::min(offset, std::max(0., meta.duration - step));
        seekTo(reader.Get(), offset + std::max(0., origin));
        held = false;
        de265_reset(ctx);
        flushed = done = false;
        still = true;
        last = -1;
        if (sound)
            sound->reset(offset);
        anchor = Clock::now();
    }
    double control(unsigned op, double value) {
        switch (op) {
        case 1:
            if (!playing) {
                anchor = Clock::now();
                playing = true;
            }
            break;
        case 2:
            offset = position();
            playing = false;
            if (sound)
                sound->voice->Stop();
            break;
        case 3:
            seek(value);
            break;
        case 4:
            offset = position();
            anchor = Clock::now();
            speed = std::clamp(value, 0.1, 4.);
            if (sound)
                sound->voice->SetFrequencyRatio(float(speed));
            break;
        case 5:
            control(2, 0);
            seek((last >= 0 ? last : offset) + value * step);
            break;
        case 6:
            volume = std::clamp(value, 0., 1.);
            break;
        case 7:
            mute = value != 0;
            break;
        case 8:
            return position();
        case 9:
            return done ? 1. : 0.;
        }
        if (sound)
            sound->voice->SetVolume(mute ? 0.f : float(volume));
        return 0;
    }
    // Indices are rebuilt only when the output size changes. Average four
    // subpixel samples for strong reductions, interpolate adjacent samples
    // for near-native output. No full-resolution RGB intermediate.
    struct Axis {
        UINT32 a, b, weight, chroma;
    };
    static Axis axis(UINT32 i, UINT32 input, UINT32 output) {
        double ratio = double(input) / output;
        double center = (i + .5) * ratio;
        UINT32 uv = std::min(UINT32(center) / 2, (input - 1) / 2);
        if (ratio >= 2.) {
            return {UINT32(center - .25 * ratio), std::min(input - 1, UINT32(center + .25 * ratio)),
                    128, uv};
        }
        double p = std::max(0., center - .5);
        auto a = UINT32(p);
        return {a, std::min(input - 1, a + 1), UINT32((p - a) * 256 + .5), uv};
    }
    std::vector<Axis> columns;
    UINT32 width{}, height{};
    bool held{};
    template <class T> void render(const de265_image *img, BYTE *out, int shift) {
        int stride[3]{};
        const BYTE *plane[3]{};
        for (int c = 0; c < 3; c++) {
            plane[c] = de265_get_image_plane(img, c, &stride[c]);
            if (!plane[c] || de265_get_bits_per_pixel(img, c) != 8 + shift ||
                de265_get_image_width(img, c) != int(c ? (meta.width + 1) / 2 : meta.width) ||
                de265_get_image_height(img, c) != int(c ? (meta.height + 1) / 2 : meta.height))
                throw MF_E_INVALIDMEDIATYPE;
        }
        const bool full = de265_get_image_full_range_flag(img) == 1;
        int matrix = de265_get_image_matrix_coefficients(img);
        const bool hd = matrix == 1 || (matrix == 2 && meta.height >= 720);
        const int yscale = full ? 256 : 298;
        const int rv = full ? (hd ? 403 : 359) : (hd ? 459 : 409);
        const int gu = full ? (hd ? 48 : 88) : (hd ? 55 : 100);
        const int gv = full ? (hd ? 120 : 183) : (hd ? 136 : 208);
        const int bu = full ? (hd ? 475 : 454) : (hd ? 541 : 516);
        if (width != meta.width || height != meta.height) {
            if (columns.size() != width) {
                columns.resize(width);
                for (UINT32 x = 0; x < width; ++x)
                    columns[x] = axis(x, meta.width, width);
            }
            for (UINT32 y = 0; y < height; ++y) {
                auto row = axis(y, meta.height, height);
                auto top = reinterpret_cast<const T *>(plane[0] + row.a * stride[0]);
                auto bottom = reinterpret_cast<const T *>(plane[0] + row.b * stride[0]);
                auto U = reinterpret_cast<const T *>(plane[1] + row.chroma * stride[1]);
                auto V = reinterpret_cast<const T *>(plane[2] + row.chroma * stride[2]);
                for (const auto &col : columns) {
                    auto wa = 256 - col.weight;
                    auto a = top[col.a] * wa + top[col.b] * col.weight;
                    auto b = bottom[col.a] * wa + bottom[col.b] * col.weight;
                    int value =
                        int((a * (256 - row.weight) + b * row.weight + 32768) >> (16 + shift));
                    int l = (value - (full ? 0 : 16)) * yscale + 128;
                    int u = (U[col.chroma] >> shift) - 128, v = (V[col.chroma] >> shift) - 128;
                    *out++ = BYTE(std::clamp((l + bu * u) >> 8, 0, 255));
                    *out++ = BYTE(std::clamp((l - gu * u - gv * v) >> 8, 0, 255));
                    *out++ = BYTE(std::clamp((l + rv * v) >> 8, 0, 255));
                    *out++ = 255;
                }
            }
            return;
        }
        for (UINT32 y = 0; y < meta.height; ++y) {
            auto Y = reinterpret_cast<const T *>(plane[0] + y * stride[0]);
            auto U = reinterpret_cast<const T *>(plane[1] + (y / 2) * stride[1]);
            auto V = reinterpret_cast<const T *>(plane[2] + (y / 2) * stride[2]);
            // SSE2 is baseline on Windows x64. Use the same fixed-point matrix
            // and rounding as the scalar tail, with 32-bit intermediate sums.
            UINT32 x = 0;
            const auto zero = _mm_setzero_si128();
            auto expand = [&](const T *src) {
                if constexpr (sizeof(T) == 1)
                    return _mm_unpacklo_epi8(
                        _mm_loadl_epi64(reinterpret_cast<const __m128i *>(src)), zero);
                else
                    return _mm_srli_epi16(_mm_loadu_si128(reinterpret_cast<const __m128i *>(src)),
                                          2);
            };
            for (; x + 16 <= meta.width; x += 16) {
                auto u = _mm_sub_epi16(expand(U + x / 2), _mm_set1_epi16(128));
                auto v = _mm_sub_epi16(expand(V + x / 2), _mm_set1_epi16(128));
                auto uvlo = _mm_unpacklo_epi16(u, v);
                auto uvhi = _mm_unpackhi_epi16(u, v);
                auto convert = [&](UINT32 index, __m128i uv) {
                    auto l = _mm_sub_epi16(expand(Y + index), _mm_set1_epi16(full ? 0 : 16));
                    auto coeff = _mm_set1_epi32(yscale | (128 << 16));
                    auto one = _mm_set1_epi16(1);
                    auto lo = _mm_madd_epi16(_mm_unpacklo_epi16(l, one), coeff);
                    auto hi = _mm_madd_epi16(_mm_unpackhi_epi16(l, one), coeff);
                    auto channel = [&](int a, int b) {
                        auto weights = _mm_set1_epi32((unsigned(b) << 16) | (unsigned(a) & 65535));
                        auto chroma = _mm_madd_epi16(uv, weights);
                        auto first = _mm_add_epi32(lo, _mm_unpacklo_epi32(chroma, chroma));
                        auto second = _mm_add_epi32(hi, _mm_unpackhi_epi32(chroma, chroma));
                        auto words =
                            _mm_packs_epi32(_mm_srai_epi32(first, 8), _mm_srai_epi32(second, 8));
                        return _mm_packus_epi16(words, zero);
                    };
                    auto bg = _mm_unpacklo_epi8(channel(bu, 0), channel(-gu, -gv));
                    auto ra = _mm_unpacklo_epi8(channel(0, rv), _mm_set1_epi8(-1));
                    _mm_storeu_si128(reinterpret_cast<__m128i *>(out), _mm_unpacklo_epi16(bg, ra));
                    _mm_storeu_si128(reinterpret_cast<__m128i *>(out + 16),
                                     _mm_unpackhi_epi16(bg, ra));
                    out += 32;
                };
                convert(x, uvlo);
                convert(x + 8, uvhi);
            }
            for (; x < meta.width; ++x) {
                int l = ((Y[x] >> shift) - (full ? 0 : 16)) * yscale + 128;
                int u = (U[x / 2] >> shift) - 128, v = (V[x / 2] >> shift) - 128;
                *out++ = BYTE(std::clamp((l + bu * u) >> 8, 0, 255));
                *out++ = BYTE(std::clamp((l - gu * u - gv * v) >> 8, 0, 255));
                *out++ = BYTE(std::clamp((l + rv * v) >> 8, 0, 255));
                *out++ = 255;
            }
        }
    }
    void draw(const de265_image *img, BYTE *out) {
        if (de265_get_chroma_format(img) != de265_chroma_420)
            throw MF_E_INVALIDMEDIATYPE;
        int bits = de265_get_bits_per_pixel(img, 0);
        if (bits == 8)
            render<BYTE>(img, out, 0);
        else if (bits == 10)
            render<UINT16>(img, out, 2);
        else
            throw MF_E_INVALIDMEDIATYPE;
    }
    int pixels(BYTE *out, size_t size, UINT32 w, UINT32 h) {
        if (!w || !h || w > meta.width || h > meta.height || size != size_t(w) * h * 4)
            throw E_INVALIDARG;
        bool changed = w != width || h != height;
        width = w;
        height = h;
        // Keep the current picture in the decoder until the next frame is
        // due. A paused resize can redraw it without a seek or a copy.
        if (held && changed) {
            auto img = de265_peek_next_picture(ctx);
            if (!img)
                throw E_FAIL;
            draw(img, out);
            return 1;
        }
        // With variable frame intervals the last picture may already have
        // been released while waiting for the following timestamp.
        if (changed && !held && !playing && !still && last >= 0) {
            const double saved = offset;
            seek(last);
            offset = saved;
        }
        if (done || (!playing && !still))
            return 0;
        if (playing && sound && !still) {
            sound->pump(position());
            sound->voice->Start();
        }
        if (held) {
            if (position() + .002 < last + step &&
                (meta.duration <= 0 || position() < meta.duration))
                return 0;
            de265_release_next_picture(ctx);
            held = false;
        }
        // Bound work per host tick during a long seek.
        for (int i = 0; i < 8; i++) {
            auto img = picture();
            if (!img) {
                if (still || meta.duration <= 0 || position() >= meta.duration - step / 2) {
                    control(2, 0);
                    done = true;
                }
                return 0;
            }
            double pts = de265_get_image_PTS(img) / ticks - origin;
            if (!still && pts > position() + .002)
                return 0;
            if (pts + step * .55 < (still ? offset : position()) && pts + step < meta.duration) {
                de265_release_next_picture(ctx);
                continue;
            }
            draw(img, out);
            held = true;
            last = pts;
            if (still) {
                still = false;
                if (playing && sound)
                    sound->pump(offset);
                anchor = Clock::now();
            }
            if (playing && sound)
                sound->voice->Start();
            return 1;
        }
        return 0;
    }
};

#define API extern "C" __declspec(dllexport)
API HRESULT isark_open(const wchar_t *path, Metadata *info, Player **output) noexcept {
    try {
        auto p = std::make_unique<Player>();
        if (!p->open(path))
            return S_FALSE;
        *info = p->meta;
        *output = p.release();
        return S_OK;
    } catch (HRESULT hr) {
        return hr;
    } catch (...) {
        return E_FAIL;
    }
}
API void isark_close(Player *p) noexcept { delete p; }
API double isark_control(Player *p, unsigned op, double value) noexcept {
    try {
        return p->control(op, value);
    } catch (...) {
        p->done = true;
        return 0;
    }
}
API HRESULT isark_pixels_scaled(Player *p, BYTE *dst, size_t size, UINT32 width,
                                UINT32 height) noexcept {
    try {
        return p->pixels(dst, size, width, height);
    } catch (HRESULT hr) {
        return hr;
    } catch (...) {
        return E_FAIL;
    }
}
