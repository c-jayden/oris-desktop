// Windows WASAPI audio sensing (mute, built-in speaker vs headphones,
// microphone activity), per-session media ducking, and read-only ConsentStore
// device-in-use checks. Never captures audio or opens camera hardware.
#include "WindowsSupport.h"
#include <audiopolicy.h>
#include <endpointvolume.h>
#include <mmdeviceapi.h>
#include <propsys.h>
#include <wrl/client.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cwctype>
#include <iterator>
#include <mutex>
#include <string>
#include <vector>

using Microsoft::WRL::ComPtr;

namespace {

// Define canonical property keys inline so MSVC linking never depends on
// INITGUID or SDK-specific uuid.lib exports.
constexpr PROPERTYKEY kPkeyDeviceFriendlyName = {
    {0xa45c254e, 0xdf1c, 0x4efd, {0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0}},
    14};
constexpr PROPERTYKEY kPkeyDeviceEnumeratorName = {
    {0xa45c254e, 0xdf1c, 0x4efd, {0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0}},
    24};
constexpr PROPERTYKEY kPkeyAudioEndpointFormFactor = {
    {0x1da5d803, 0xd492, 0x4edd, {0x8c, 0x23, 0xe0, 0xc0, 0xff, 0xee, 0x7f, 0x0e}},
    0};

struct CoInitGuard {
    bool shouldUninit = false;
    CoInitGuard() {
        HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
        if (hr == S_OK || hr == S_FALSE) {
            shouldUninit = true;
        }
    }
    ~CoInitGuard() {
        if (shouldUninit) {
            CoUninitialize();
        }
    }
    CoInitGuard(const CoInitGuard &) = delete;
    CoInitGuard &operator=(const CoInitGuard &) = delete;
};

std::wstring to_upper(std::wstring value) {
    std::transform(value.begin(), value.end(), value.begin(),
                   [](wchar_t c) { return static_cast<wchar_t>(towupper(c)); });
    return value;
}

std::wstring read_prop_string(IPropertyStore *store, const PROPERTYKEY &key) {
    if (!store)
        return {};
    PROPVARIANT value;
    PropVariantInit(&value);
    std::wstring result;
    if (SUCCEEDED(store->GetValue(key, &value))) {
        if (value.vt == VT_LPWSTR && value.pwszVal) {
            result = value.pwszVal;
        }
        PropVariantClear(&value);
    }
    return result;
}

bool read_prop_u32(IPropertyStore *store, const PROPERTYKEY &key, UINT32 &out) {
    if (!store)
        return false;
    PROPVARIANT value;
    PropVariantInit(&value);
    bool ok = false;
    if (SUCCEEDED(store->GetValue(key, &value))) {
        if (value.vt == VT_UI4) {
            out = value.ulVal;
            ok = true;
        }
        PropVariantClear(&value);
    }
    return ok;
}

bool create_enumerator(ComPtr<IMMDeviceEnumerator> &out) {
    return SUCCEEDED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr,
                                      CLSCTX_ALL, IID_PPV_ARGS(&out))) &&
           out != nullptr;
}

// Returns 1 if the device is a built-in speaker, 0 if external/headphones, -1 if unknown.
int classify_render_device_builtin(IMMDevice *device) {
    if (!device)
        return -1;
    ComPtr<IPropertyStore> store;
    if (FAILED(device->OpenPropertyStore(STGM_READ, &store)) || !store)
        return -1;

    UINT32 rawForm = static_cast<UINT32>(UnknownFormFactor);
    bool hasForm = read_prop_u32(store.Get(), kPkeyAudioEndpointFormFactor, rawForm);
    std::wstring enumerator =
        to_upper(read_prop_string(store.Get(), kPkeyDeviceEnumeratorName));
    std::wstring friendly =
        to_upper(read_prop_string(store.Get(), kPkeyDeviceFriendlyName));

    if (hasForm) {
        switch (static_cast<EndpointFormFactor>(rawForm)) {
        case Headphones:
        case Headset:
        case LineLevel:
        case SPDIF:
        case DigitalAudioDisplayDevice:
        case RemoteNetworkDevice:
        case Handset:
        case UnknownDigitalPassthrough:
            return 0;
        case Speakers:
            // Bluetooth or USB audio endpoints are external even when reported as Speakers.
            if (enumerator.find(L"BTH") != std::wstring::npos ||
                enumerator.find(L"USB") != std::wstring::npos ||
                friendly.find(L"BLUETOOTH") != std::wstring::npos ||
                friendly.find(L"AIRPODS") != std::wstring::npos ||
                friendly.find(L"HEADPHONE") != std::wstring::npos ||
                friendly.find(L"HEADSET") != std::wstring::npos ||
                friendly.find(L"EARBUD") != std::wstring::npos) {
                return 0;
            }
            return 1;
        default:
            break;
        }
    }

    if (enumerator.find(L"BTH") != std::wstring::npos ||
        enumerator.find(L"USB") != std::wstring::npos) {
        return 0;
    }
    if (friendly.find(L"HEADPHONE") != std::wstring::npos ||
        friendly.find(L"HEADSET") != std::wstring::npos ||
        friendly.find(L"AIRPODS") != std::wstring::npos) {
        return 0;
    }
    if (friendly.find(L"SPEAKER") != std::wstring::npos ||
        friendly.find(L"扬声器") != std::wstring::npos) {
        return 1;
    }
    return -1;
}

bool consent_subkey_active(HKEY root, const wchar_t *subkeyName,
                           const std::wstring &selfNeedle) {
    if (!selfNeedle.empty()) {
        std::wstring upperKey = to_upper(subkeyName);
        if (upperKey.find(selfNeedle) != std::wstring::npos) {
            return false;
        }
    }
    HKEY key = nullptr;
    if (RegOpenKeyExW(root, subkeyName, 0, KEY_READ, &key) != ERROR_SUCCESS) {
        return false;
    }
    ULONGLONG started = 0;
    ULONGLONG stopped = 1;
    DWORD type = 0;
    DWORD size = sizeof(started);
    bool hasStart =
        RegQueryValueExW(key, L"LastUsedTimeStart", nullptr, &type,
                         reinterpret_cast<LPBYTE>(&started), &size) == ERROR_SUCCESS &&
        type == REG_QWORD;
    size = sizeof(stopped);
    bool hasStop =
        RegQueryValueExW(key, L"LastUsedTimeStop", nullptr, &type,
                         reinterpret_cast<LPBYTE>(&stopped), &size) == ERROR_SUCCESS &&
        type == REG_QWORD;
    RegCloseKey(key);
    return hasStart && hasStop && started > 0 && stopped == 0;
}

bool scan_consent_tree(HKEY parent, const std::wstring &selfNeedle) {
    DWORD index = 0;
    wchar_t name[512];
    for (;;) {
        DWORD nameLen = static_cast<DWORD>(std::size(name));
        LONG status = RegEnumKeyExW(parent, index++, name, &nameLen, nullptr,
                                    nullptr, nullptr, nullptr);
        if (status == ERROR_NO_MORE_ITEMS) {
            break;
        }
        if (status != ERROR_SUCCESS) {
            continue;
        }
        if (_wcsicmp(name, L"NonPackaged") == 0) {
            HKEY nonPackaged = nullptr;
            if (RegOpenKeyExW(parent, L"NonPackaged", 0, KEY_READ, &nonPackaged) ==
                ERROR_SUCCESS) {
                bool found = scan_consent_tree(nonPackaged, selfNeedle);
                RegCloseKey(nonPackaged);
                if (found)
                    return true;
            }
            continue;
        }
        if (consent_subkey_active(parent, name, selfNeedle)) {
            return true;
        }
    }
    return false;
}

struct DuckedSession {
    std::wstring sessionId;
    float originalVolume = 1.0f;
    float duckedVolume = 0.0f;
};

struct ActiveDuck {
    unsigned int token = 0;
    std::vector<DuckedSession> sessions;
};

std::mutex duckMutex;
std::atomic<unsigned int> nextDuckToken{1};
std::vector<ActiveDuck> activeDucks;
std::once_flag duckExitHookOnce;

void collect_all_active_render_endpoints(IMMDeviceEnumerator *enumerator,
                                         std::vector<ComPtr<IMMDevice>> &devices) {
    ComPtr<IMMDeviceCollection> collection;
    if (FAILED(enumerator->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE,
                                              &collection)) ||
        !collection) {
        return;
    }
    UINT count = 0;
    if (FAILED(collection->GetCount(&count)))
        return;
    for (UINT i = 0; i < count; ++i) {
        ComPtr<IMMDevice> device;
        if (SUCCEEDED(collection->Item(i, &device)) && device) {
            devices.push_back(device);
        }
    }
}

void restore_ducked_sessions(const std::vector<DuckedSession> &toRestore) {
    if (toRestore.empty())
        return;
    CoInitGuard com;
    ComPtr<IMMDeviceEnumerator> enumerator;
    if (!create_enumerator(enumerator))
        return;
    // Enumerate ALL active render endpoints so switching default device mid-speech
    // still restores sessions ducked on the previous output device.
    std::vector<ComPtr<IMMDevice>> endpoints;
    collect_all_active_render_endpoints(enumerator.Get(), endpoints);
    for (auto &device : endpoints) {
        ComPtr<IAudioSessionManager2> manager;
        if (FAILED(device->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL,
                                    nullptr,
                                    reinterpret_cast<void **>(
                                        manager.GetAddressOf()))) ||
            !manager) {
            continue;
        }
        ComPtr<IAudioSessionEnumerator> sessions;
        if (FAILED(manager->GetSessionEnumerator(&sessions)) || !sessions)
            continue;
        int count = 0;
        if (FAILED(sessions->GetCount(&count)))
            continue;
        for (int i = 0; i < count; ++i) {
            ComPtr<IAudioSessionControl> control;
            if (FAILED(sessions->GetSession(i, &control)) || !control)
                continue;
            ComPtr<IAudioSessionControl2> control2;
            if (FAILED(control.As(&control2)) || !control2)
                continue;
            LPWSTR rawId = nullptr;
            if (FAILED(control2->GetSessionInstanceIdentifier(&rawId)) || !rawId)
                continue;
            std::wstring sid(rawId);
            CoTaskMemFree(rawId);

            for (const auto &entry : toRestore) {
                if (entry.sessionId == sid) {
                    ComPtr<ISimpleAudioVolume> volume;
                    if (SUCCEEDED(control.As(&volume)) && volume) {
                        float currentVol = 0.0f;
                        // Respect manual volume adjustments made by the user while Oris was speaking.
                        if (SUCCEEDED(volume->GetMasterVolume(&currentVol)) &&
                            std::fabs(currentVol - entry.duckedVolume) <= 0.02f) {
                            volume->SetMasterVolume(entry.originalVolume, nullptr);
                        }
                    }
                    break;
                }
            }
        }
    }
}

void restore_all_ducks_internal() {
    std::vector<DuckedSession> all;
    {
        std::lock_guard<std::mutex> lock(duckMutex);
        for (auto &duck : activeDucks) {
            for (auto &session : duck.sessions) {
                all.push_back(std::move(session));
            }
        }
        activeDucks.clear();
    }
    restore_ducked_sessions(all);
}

void collect_render_endpoints(IMMDeviceEnumerator *enumerator,
                              std::vector<ComPtr<IMMDevice>> &devices) {
    ComPtr<IMMDevice> consoleDev;
    if (SUCCEEDED(enumerator->GetDefaultAudioEndpoint(eRender, eConsole,
                                                      &consoleDev)) &&
        consoleDev) {
        devices.push_back(consoleDev);
    }
    ComPtr<IMMDevice> mediaDev;
    if (SUCCEEDED(enumerator->GetDefaultAudioEndpoint(eRender, eMultimedia,
                                                      &mediaDev)) &&
        mediaDev) {
        LPWSTR idA = nullptr;
        LPWSTR idB = nullptr;
        bool same = false;
        if (!devices.empty() && SUCCEEDED(devices[0]->GetId(&idA)) &&
            SUCCEEDED(mediaDev->GetId(&idB)) && idA && idB) {
            same = (_wcsicmp(idA, idB) == 0);
        }
        if (idA)
            CoTaskMemFree(idA);
        if (idB)
            CoTaskMemFree(idB);
        if (!same) {
            devices.push_back(mediaDev);
        }
    }
}

} // namespace

// Shared internal helper used by WindowsBridge.cpp for webcam & microphone ConsentStore checks.
bool oris_win_consent_store_in_use(const wchar_t *capability, bool excludeSelf) {
    if (!capability || !*capability)
        return false;
    std::wstring path =
        L"Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\";
    path += capability;
    HKEY root = nullptr;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, path.c_str(), 0, KEY_READ, &root) !=
        ERROR_SUCCESS) {
        return false;
    }
    std::wstring selfNeedle;
    if (excludeSelf) {
        wchar_t exe[MAX_PATH * 2]{};
        DWORD len = GetModuleFileNameW(nullptr, exe, static_cast<DWORD>(std::size(exe)));
        if (len > 0 && len < std::size(exe)) {
            selfNeedle.assign(exe, len);
            std::replace(selfNeedle.begin(), selfNeedle.end(), L'\\', L'#');
            selfNeedle = to_upper(selfNeedle);
        }
    }
    bool active = scan_consent_tree(root, selfNeedle);
    RegCloseKey(root);
    return active;
}

extern "C" int oris_win_output_muted() {
    CoInitGuard com;
    ComPtr<IMMDeviceEnumerator> enumerator;
    if (!create_enumerator(enumerator))
        return -1;
    ComPtr<IMMDevice> device;
    if (FAILED(enumerator->GetDefaultAudioEndpoint(eRender, eConsole, &device)) ||
        !device) {
        return -1;
    }
    ComPtr<IAudioEndpointVolume> endpointVolume;
    if (FAILED(device->Activate(__uuidof(IAudioEndpointVolume), CLSCTX_ALL,
                                nullptr,
                                reinterpret_cast<void **>(
                                    endpointVolume.GetAddressOf()))) ||
        !endpointVolume) {
        return -1;
    }
    BOOL muted = FALSE;
    if (FAILED(endpointVolume->GetMute(&muted))) {
        return -1;
    }
    return muted ? 1 : 0;
}

extern "C" int oris_win_output_device_builtin_state(const char *rawName) {
    CoInitGuard com;
    ComPtr<IMMDeviceEnumerator> enumerator;
    if (!create_enumerator(enumerator))
        return -1;

    std::string requested = rawName ? rawName : "";
    while (!requested.empty() &&
           (requested.back() == ' ' || requested.back() == '\t' ||
            requested.back() == '\r' || requested.back() == '\n')) {
        requested.pop_back();
    }
    size_t start = 0;
    while (start < requested.size() &&
           (requested[start] == ' ' || requested[start] == '\t' ||
            requested[start] == '\r' || requested[start] == '\n')) {
        ++start;
    }
    requested = requested.substr(start);

    if (requested.empty() || requested == "default") {
        ComPtr<IMMDevice> device;
        if (FAILED(enumerator->GetDefaultAudioEndpoint(eRender, eConsole,
                                                       &device)) ||
            !device) {
            return -1;
        }
        return classify_render_device_builtin(device.Get());
    }

    std::wstring target = oris_utf16(requested.c_str());
    if (target.empty())
        return -1;

    ComPtr<IMMDeviceCollection> collection;
    if (FAILED(enumerator->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE,
                                              &collection)) ||
        !collection) {
        return -1;
    }
    UINT count = 0;
    if (FAILED(collection->GetCount(&count)))
        return -1;

    ComPtr<IMMDevice> fuzzyMatch;
    for (UINT i = 0; i < count; ++i) {
        ComPtr<IMMDevice> device;
        if (FAILED(collection->Item(i, &device)) || !device)
            continue;
        ComPtr<IPropertyStore> store;
        if (FAILED(device->OpenPropertyStore(STGM_READ, &store)) || !store)
            continue;
        std::wstring friendly = read_prop_string(store.Get(), kPkeyDeviceFriendlyName);
        if (friendly == target) {
            return classify_render_device_builtin(device.Get());
        }
        if (!fuzzyMatch && !friendly.empty() &&
            (friendly.find(target) != std::wstring::npos ||
             target.find(friendly) != std::wstring::npos)) {
            fuzzyMatch = device;
        }
    }
    if (fuzzyMatch) {
        return classify_render_device_builtin(fuzzyMatch.Get());
    }
    return -1;
}

extern "C" int oris_win_microphone_busy() {
    CoInitGuard com;
    DWORD selfPid = GetCurrentProcessId();
    ComPtr<IMMDeviceEnumerator> enumerator;
    bool inspectedWasapi = false;
    if (create_enumerator(enumerator)) {
        ComPtr<IMMDeviceCollection> captures;
        if (SUCCEEDED(enumerator->EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE,
                                                     &captures)) &&
            captures) {
            inspectedWasapi = true;
            UINT devCount = 0;
            if (SUCCEEDED(captures->GetCount(&devCount))) {
                for (UINT i = 0; i < devCount; ++i) {
                    ComPtr<IMMDevice> device;
                    if (FAILED(captures->Item(i, &device)) || !device)
                        continue;
                    ComPtr<IAudioSessionManager2> manager;
                    if (FAILED(device->Activate(
                            __uuidof(IAudioSessionManager2), CLSCTX_ALL, nullptr,
                            reinterpret_cast<void **>(manager.GetAddressOf()))) ||
                        !manager) {
                        continue;
                    }
                    ComPtr<IAudioSessionEnumerator> sessions;
                    if (FAILED(manager->GetSessionEnumerator(&sessions)) || !sessions)
                        continue;
                    int sessionCount = 0;
                    if (FAILED(sessions->GetCount(&sessionCount)))
                        continue;
                    for (int s = 0; s < sessionCount; ++s) {
                        ComPtr<IAudioSessionControl> control;
                        if (FAILED(sessions->GetSession(s, &control)) || !control)
                            continue;
                        AudioSessionState state = AudioSessionStateInactive;
                        if (FAILED(control->GetState(&state)) ||
                            state != AudioSessionStateActive) {
                            continue;
                        }
                        ComPtr<IAudioSessionControl2> control2;
                        if (SUCCEEDED(control.As(&control2)) && control2) {
                            DWORD pid = 0;
                            if (SUCCEEDED(control2->GetProcessId(&pid)) &&
                                pid == selfPid) {
                                continue;
                            }
                        }
                        return 1;
                    }
                }
            }
        }
    }
    if (oris_win_consent_store_in_use(L"microphone", true)) {
        return 1;
    }
    return inspectedWasapi ? 0 : -1;
}

extern "C" unsigned int oris_win_begin_media_duck() {
    CoInitGuard com;
    ComPtr<IMMDeviceEnumerator> enumerator;
    if (!create_enumerator(enumerator))
        return 0;

    std::vector<ComPtr<IMMDevice>> endpoints;
    collect_render_endpoints(enumerator.Get(), endpoints);
    if (endpoints.empty())
        return 0;

    DWORD selfPid = GetCurrentProcessId();
    std::vector<DuckedSession> ducked;
    constexpr float kDuckFactor = 0.25f;

    for (auto &device : endpoints) {
        ComPtr<IAudioSessionManager2> manager;
        if (FAILED(device->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL,
                                    nullptr,
                                    reinterpret_cast<void **>(
                                        manager.GetAddressOf()))) ||
            !manager) {
            continue;
        }
        ComPtr<IAudioSessionEnumerator> sessions;
        if (FAILED(manager->GetSessionEnumerator(&sessions)) || !sessions)
            continue;
        int count = 0;
        if (FAILED(sessions->GetCount(&count)))
            continue;
        for (int i = 0; i < count; ++i) {
            ComPtr<IAudioSessionControl> control;
            if (FAILED(sessions->GetSession(i, &control)) || !control)
                continue;
            AudioSessionState state = AudioSessionStateInactive;
            if (FAILED(control->GetState(&state)) || state != AudioSessionStateActive)
                continue;
            ComPtr<IAudioSessionControl2> control2;
            if (FAILED(control.As(&control2)) || !control2)
                continue;
            DWORD pid = 0;
            if (SUCCEEDED(control2->GetProcessId(&pid)) && pid == selfPid)
                continue;
            if (control2->IsSystemSoundsSession() == S_OK)
                continue;

            LPWSTR rawId = nullptr;
            if (FAILED(control2->GetSessionInstanceIdentifier(&rawId)) || !rawId)
                continue;
            std::wstring sid(rawId);
            CoTaskMemFree(rawId);

            bool duplicate = false;
            for (const auto &item : ducked) {
                if (item.sessionId == sid) {
                    duplicate = true;
                    break;
                }
            }
            if (duplicate)
                continue;

            ComPtr<ISimpleAudioVolume> volume;
            if (FAILED(control.As(&volume)) || !volume)
                continue;
            BOOL muted = FALSE;
            if (SUCCEEDED(volume->GetMute(&muted)) && muted)
                continue;
            float current = 0.0f;
            if (FAILED(volume->GetMasterVolume(&current)) || current <= 0.05f)
                continue;

            float attenuated = std::max(0.05f, current * kDuckFactor);
            if (SUCCEEDED(volume->SetMasterVolume(attenuated, nullptr))) {
                ducked.push_back(DuckedSession{std::move(sid), current, attenuated});
            }
        }
    }

    if (ducked.empty())
        return 0;

    unsigned int token = nextDuckToken.fetch_add(1);
    if (token == 0) {
        token = nextDuckToken.fetch_add(1);
    }
    std::call_once(duckExitHookOnce, [] { std::atexit(restore_all_ducks_internal); });
    std::lock_guard<std::mutex> lock(duckMutex);
    activeDucks.push_back(ActiveDuck{token, std::move(ducked)});
    return token;
}

extern "C" void oris_win_end_media_duck(unsigned int token) {
    if (token == 0)
        return;
    std::vector<DuckedSession> toRestore;
    {
        std::lock_guard<std::mutex> lock(duckMutex);
        auto it = std::find_if(activeDucks.begin(), activeDucks.end(),
                               [token](const ActiveDuck &entry) {
                                   return entry.token == token;
                               });
        if (it == activeDucks.end())
            return;
        toRestore = std::move(it->sessions);
        activeDucks.erase(it);
    }
    restore_ducked_sessions(toRestore);
}

extern "C" void oris_win_restore_all_media_ducks() {
    restore_all_ducks_internal();
}
