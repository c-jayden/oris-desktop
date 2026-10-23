// Media Foundation capture stays on one worker. Frames remain in memory.
#include "WindowsSupport.h"
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <wrl/client.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <vector>
#include <limits>

extern "C" int oris_win_blocked();
using Microsoft::WRL::ComPtr;
namespace {
struct FrameState {
    std::mutex mutex;
    std::condition_variable ready;
    ComPtr<IMFSample> sample;
    HRESULT status = S_OK;
    DWORD flags = 0;
    bool received = false;
    bool cancelled = false;
};
class ReaderCallback final : public IMFSourceReaderCallback {
    std::atomic<ULONG> references{1};
    std::shared_ptr<FrameState> state;

  public:
    explicit ReaderCallback(std::shared_ptr<FrameState> value)
        : state(std::move(value)) {}
    STDMETHODIMP QueryInterface(REFIID id, void **value) override {
        if (!value)
            return E_POINTER;
        *value = nullptr;
        if (id == __uuidof(IUnknown) ||
            id == __uuidof(IMFSourceReaderCallback)) {
            *value = static_cast<IMFSourceReaderCallback *>(this);
            AddRef();
            return S_OK;
        }
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return ++references; }
    STDMETHODIMP_(ULONG) Release() override {
        ULONG remaining = --references;
        if (!remaining)
            delete this;
        return remaining;
    }
    STDMETHODIMP OnReadSample(HRESULT status, DWORD, DWORD flags, LONGLONG,
                              IMFSample *sample) override {
        std::lock_guard<std::mutex> lock(state->mutex);
        if (state->cancelled)
            return S_OK;
        state->status = (flags & MF_SOURCE_READERF_ENDOFSTREAM)
                            ? MF_E_END_OF_STREAM
                            : status;
        state->flags = flags;
        state->sample = sample;
        state->received = true;
        state->ready.notify_all();
        return S_OK;
    }
    STDMETHODIMP OnFlush(DWORD) override { return S_OK; }
    STDMETHODIMP OnEvent(DWORD, IMFMediaEvent *) override { return S_OK; }
};
ComPtr<IMFMediaSource> source;
ComPtr<IMFSourceReader> reader;
std::mutex stateMutex;
std::shared_ptr<FrameState> frameState;
UINT32 width = 0, height = 0;
LONG stride = 0;
std::string activeDevice;
std::string activeName;

HRESULT initialize() {
    // All ordinary calls originate from the same Rust camera worker.
    static HRESULT status = [] {
        HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
        return FAILED(hr) ? hr : MFStartup(MF_VERSION, MFSTARTUP_FULL);
    }();
    return status;
}
int error_code(HRESULT status) {
    if (status == E_ACCESSDENIED ||
        status == HRESULT_FROM_WIN32(ERROR_ACCESS_DENIED))
        return -1;
    if (status == HRESULT_FROM_WIN32(ERROR_SHARING_VIOLATION) ||
        status == MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED)
        return -2;
    return -4;
}
struct Devices {
    IMFActivate **values = nullptr;
    UINT32 size = 0;
    ~Devices() {
        for (UINT32 i = 0; i < size; ++i)
            values[i]->Release();
        CoTaskMemFree(values);
    }
    HRESULT load() {
        HRESULT hr = initialize();
        if (FAILED(hr))
            return hr;
        ComPtr<IMFAttributes> attributes;
        hr = MFCreateAttributes(&attributes, 1);
        if (SUCCEEDED(hr))
            hr = attributes->SetGUID(
                MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
        return FAILED(hr)
                   ? hr
                   : MFEnumDeviceSources(attributes.Get(), &values, &size);
    }
};
std::string attribute(IMFAttributes *attributes, const GUID &key) {
    WCHAR *value = nullptr;
    UINT32 length = 0;
    if (FAILED(attributes->GetAllocatedString(key, &value, &length)))
        return {};
    std::string output = oris_utf8(std::wstring(value, length));
    CoTaskMemFree(value);
    return output;
}
void close_camera() {
    std::shared_ptr<FrameState> state;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        state = frameState;
        frameState.reset();
    }
    if (state) {
        std::lock_guard<std::mutex> lock(state->mutex);
        state->cancelled = true;
        state->ready.notify_all();
    }
    if (reader)
        reader->Flush(MF_SOURCE_READER_ALL_STREAMS);
    reader.Reset();
    if (source)
        source->Shutdown();
    source.Reset();
    activeDevice.clear();
    activeName.clear();
    width = height = 0;
    stride = 0;
}
} // namespace

extern "C" char *oris_win_camera_devices() {
    Devices devices;
    HRESULT hr = devices.load();
    if (FAILED(hr))
        return oris_copy_json(
            "{\"error\":\"Camera device enumeration failed\"}");
    std::string result = "[";
    for (UINT32 i = 0; i < devices.size; ++i) {
        if (i)
            result += ',';
        result +=
            "{\"id\":" +
            oris_json_string(attribute(
                devices.values[i],
                MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)) +
            ",\"name\":" +
            oris_json_string(attribute(devices.values[i],
                                       MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)) +
            ",\"is_default\":" + (i == 0 ? "true" : "false") + "}";
    }
    return oris_copy_json(result + ']');
}
extern "C" void oris_win_camera_cancel() {
    std::shared_ptr<FrameState> state;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        state = frameState;
    }
    if (state) {
        std::lock_guard<std::mutex> lock(state->mutex);
        state->cancelled = true;
        state->ready.notify_all();
    }
}
extern "C" void oris_win_camera_close() { close_camera(); }

extern "C" char *oris_win_camera_open(const char *requested) {
    if (oris_win_blocked())
        return oris_copy_json("{\"status\":-8}");
    std::string id = requested ? requested : "";
    // Opening is intentional; reuse is handled by the worker, never by device
    // index.
    close_camera();
    Devices devices;
    HRESULT hr = devices.load();
    if (FAILED(hr))
        return oris_copy_json("{\"status\":-4}");
    IMFActivate *selected = nullptr;
    for (UINT32 i = 0; i < devices.size; ++i) {
        std::string candidate =
            attribute(devices.values[i],
                      MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK);
        // Rust resolves and persists "default" before crossing this boundary.
        if (candidate == id) {
            selected = devices.values[i];
            activeDevice = candidate;
            activeName =
                attribute(selected, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
            break;
        }
    }
    if (!selected)
        return oris_copy_json("{\"status\":-9}");
    hr = selected->ActivateObject(IID_PPV_ARGS(&source));
    auto state = std::make_shared<FrameState>();
    ComPtr<IMFAttributes> attributes;
    if (SUCCEEDED(hr))
        hr = MFCreateAttributes(&attributes, 2);
    ComPtr<IMFSourceReaderCallback> callback;
    callback.Attach(new ReaderCallback(state));
    if (SUCCEEDED(hr))
        hr = attributes->SetUnknown(MF_SOURCE_READER_ASYNC_CALLBACK,
                                    callback.Get());
    if (SUCCEEDED(hr))
        hr = attributes->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
                                   TRUE);
    if (SUCCEEDED(hr))
        hr = MFCreateSourceReaderFromMediaSource(source.Get(), attributes.Get(),
                                                 &reader);
    if (SUCCEEDED(hr))
        hr = reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS, FALSE);
    if (SUCCEEDED(hr))
        hr = reader->SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                                        TRUE);
    ComPtr<IMFMediaType> best;
    UINT64 distance = std::numeric_limits<UINT64>::max();
    if (SUCCEEDED(hr)) {
        for (DWORD index = 0; index < 512; ++index) {
            ComPtr<IMFMediaType> candidate;
            if (FAILED(reader->GetNativeMediaType(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM, index, &candidate)))
                break;
            UINT32 w = 0, h = 0;
            if (FAILED(MFGetAttributeSize(candidate.Get(), MF_MT_FRAME_SIZE, &w,
                                          &h)) ||
                !w || !h || w > 1920 || h > 1920)
                continue;
            UINT64 score =
                static_cast<UINT64>(std::abs(static_cast<int>(w) - 640)) +
                std::abs(static_cast<int>(h) - 480);
            if (score < distance) {
                best = candidate;
                distance = score;
            }
        }
        hr = best
                 ? reader->SetCurrentMediaType(
                       MF_SOURCE_READER_FIRST_VIDEO_STREAM, nullptr, best.Get())
                 : MF_E_INVALIDMEDIATYPE;
    }
    ComPtr<IMFMediaType> rgb;
    if (SUCCEEDED(hr))
        hr = MFCreateMediaType(&rgb);
    if (SUCCEEDED(hr))
        hr = rgb->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    if (SUCCEEDED(hr))
        hr = rgb->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_RGB32);
    if (SUCCEEDED(hr))
        hr = reader->SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                                         nullptr, rgb.Get());
    if (SUCCEEDED(hr))
        hr = reader->GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                                         &rgb);
    if (SUCCEEDED(hr))
        hr = MFGetAttributeSize(rgb.Get(), MF_MT_FRAME_SIZE, &width, &height);
    if (SUCCEEDED(hr)) {
        UINT32 rawStride = 0;
        if (SUCCEEDED(rgb->GetUINT32(MF_MT_DEFAULT_STRIDE, &rawStride)))
            stride = static_cast<LONG>(rawStride);
        else
            hr = MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.Data1,
                                                width, &stride);
    }
    if (FAILED(hr) || !width || !height || width > 1920 || height > 1920) {
        int status = FAILED(hr) ? error_code(hr) : -4;
        close_camera();
        return oris_copy_json("{\"status\":" + std::to_string(status) + "}");
    }
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        frameState = state;
    }
    if (oris_win_blocked()) {
        close_camera();
        return oris_copy_json("{\"status\":-8}");
    }
    return oris_copy_json(
        "{\"status\":0,\"device_id\":" + oris_json_string(activeDevice) +
        ",\"device_name\":" + oris_json_string(activeName) + "}");
}

extern "C" int oris_win_camera_frame(unsigned char **output, int *outWidth,
                                     int *outHeight) {
    if (!output || !outWidth || !outHeight)
        return -4;
    *output = nullptr;
    if (oris_win_blocked())
        return -8;
    std::shared_ptr<FrameState> state;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        state = frameState;
    }
    if (!reader || !state)
        return -4;
    ComPtr<IMFSample> sample;
    // Stream ticks may arrive without samples; bound the entire operation.
    auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!sample) {
        {
            std::lock_guard<std::mutex> lock(state->mutex);
            if (state->cancelled)
                return -8;
            state->received = false;
            state->sample.Reset();
        }
        HRESULT hr = reader->ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0,
                                        nullptr, nullptr, nullptr, nullptr);
        if (FAILED(hr))
            return error_code(hr);
        std::unique_lock<std::mutex> lock(state->mutex);
        if (!state->ready.wait_until(lock, deadline, [&] {
                return state->received || state->cancelled;
            }))
            return -5;
        if (state->cancelled || oris_win_blocked())
            return -8;
        if (FAILED(state->status))
            return error_code(state->status);
        if (state->flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED)
            return -4;
        sample = state->sample;
        if (!sample && std::chrono::steady_clock::now() >= deadline)
            return -5;
    }
    ComPtr<IMFMediaBuffer> buffer;
    HRESULT hr = sample->ConvertToContiguousBuffer(&buffer);
    if (FAILED(hr))
        return -4;
    BYTE *data = nullptr;
    LONG pitch = stride;
    DWORD length = 0;
    ComPtr<IMF2DBuffer> image;
    bool imageLocked =
        SUCCEEDED(buffer.As(&image)) && SUCCEEDED(image->Lock2D(&data, &pitch));
    if (imageLocked && std::abs(pitch) < static_cast<LONG>(width * 4)) {
        image->Unlock2D();
        return -4;
    }
    if (!imageLocked) {
        hr = buffer->Lock(&data, nullptr, &length);
        if (FAILED(hr))
            return -4;
        UINT64 required = static_cast<UINT64>(std::abs(pitch)) * height;
        if (required > length ||
            std::abs(pitch) < static_cast<LONG>(width * 4)) {
            buffer->Unlock();
            return -4;
        }
        if (pitch < 0)
            data += static_cast<size_t>(-pitch) * (height - 1);
    }
    auto bytes = static_cast<unsigned char *>(
        std::malloc(static_cast<size_t>(width) * height * 4));
    if (bytes) {
        for (UINT32 y = 0; y < height; ++y) {
            auto row = bytes + static_cast<size_t>(y) * width * 4;
            std::memcpy(row, data + static_cast<ptrdiff_t>(y) * pitch,
                        static_cast<size_t>(width) * 4);
            for (UINT32 x = 0; x < width; ++x)
                row[x * 4 + 3] = 255;
        }
    }
    if (imageLocked)
        image->Unlock2D();
    else
        buffer->Unlock();
    if (!bytes)
        return -4;
    if (oris_win_blocked()) {
        std::free(bytes);
        return -8;
    }
    *output = bytes;
    *outWidth = static_cast<int>(width);
    *outHeight = static_cast<int>(height);
    return 0;
}
