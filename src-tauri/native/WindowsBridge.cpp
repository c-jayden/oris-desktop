// Windows session signals and per-user DPAPI. No keystroke contents are
// collected.
#include "WindowsSupport.h"
#include <wtsapi32.h>
#include <wincrypt.h>
#include <shobjidl.h>
#include <tlhelp32.h>
#include <wrl/client.h>
#include <atomic>
#include <mutex>
#include <thread>

extern "C" void oris_win_camera_cancel();

namespace {
using Callback = void (*)();
std::atomic<Callback> blockCallback{nullptr};
std::atomic<Callback> activityCallback{nullptr};
std::atomic<bool> suspended{false};
std::atomic<bool> disconnected{false};
std::atomic<bool> sessionLocked{false};
std::atomic<bool> observerReady{false};
std::atomic<unsigned long long> deviceGeneration{0};
std::once_flag initialized;

bool desktop_locked() {
    HDESK desktop = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (!desktop)
        return true;
    wchar_t name[256]{};
    DWORD needed = 0;
    bool readable = GetUserObjectInformationW(desktop, UOI_NAME, name,
                                              sizeof(name), &needed) != FALSE;
    CloseDesktop(desktop);
    return !readable || _wcsicmp(name, L"Default") != 0;
}
void block() {
    oris_win_camera_cancel();
    if (auto callback = blockCallback.load())
        callback();
}
LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam,
                             LPARAM lparam) {
    switch (message) {
    case WM_DEVICECHANGE:
        ++deviceGeneration;
        return 0;
    case WM_WTSSESSION_CHANGE:
        switch (wparam) {
        case WTS_SESSION_LOCK:
            sessionLocked = true;
            block();
            break;
        case WTS_SESSION_UNLOCK:
            sessionLocked = false;
            break;
        case WTS_CONSOLE_DISCONNECT:
        case WTS_REMOTE_DISCONNECT:
        case WTS_SESSION_LOGOFF:
            disconnected = true;
            block();
            break;
        case WTS_CONSOLE_CONNECT:
        case WTS_REMOTE_CONNECT:
        case WTS_SESSION_LOGON:
            disconnected = false;
            break;
        }
        return 0;
    case WM_POWERBROADCAST:
        if (wparam == PBT_APMSUSPEND) {
            suspended = true;
            block();
        } else if (wparam == PBT_APMRESUMEAUTOMATIC ||
                   wparam == PBT_APMRESUMESUSPEND)
            suspended = false;
        return TRUE;
    case WM_DESTROY:
        WTSUnRegisterSessionNotification(window);
        observerReady = false;
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}
void observe() {
    const wchar_t *className = L"OrisSessionObserver";
    HINSTANCE instance = GetModuleHandleW(nullptr);
    WNDCLASSW cls{};
    cls.lpfnWndProc = window_proc;
    cls.hInstance = instance;
    cls.lpszClassName = className;
    if (!RegisterClassW(&cls) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
        return;
    // A hidden top-level window receives power broadcasts; HWND_MESSAGE does
    // not.
    HWND window = CreateWindowExW(0, className, L"", 0, 0, 0, 0, 0, nullptr,
                                  nullptr, instance, nullptr);
    if (!window)
        return;
    sessionLocked = desktop_locked();
    observerReady = WTSRegisterSessionNotification(
                        window, NOTIFY_FOR_THIS_SESSION) != FALSE;
    MSG message{};
    while (GetMessageW(&message, nullptr, 0, 0) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    DestroyWindow(window);
}
} // namespace

extern "C" void oris_win_free(void *value) { std::free(value); }
extern "C" void oris_win_initialize() {
    std::call_once(initialized, [] { std::thread(observe).detach(); });
}
extern "C" void oris_win_set_block_callback(Callback callback) {
    blockCallback = callback;
}
extern "C" void oris_win_set_activity_callback(Callback callback) {
    activityCallback = callback;
}
extern "C" int oris_win_blocked() {
    return !observerReady || suspended || disconnected || sessionLocked ||
           desktop_locked();
}
extern "C" unsigned long long oris_win_device_generation() {
    return deviceGeneration.load();
}
extern "C" char *oris_win_snapshot() {
    LASTINPUTINFO input{sizeof(LASTINPUTINFO), 0};
    bool available = GetLastInputInfo(&input) != FALSE;
    DWORD idle = available ? GetTickCount() - input.dwTime : 0;
    bool locked = !available || oris_win_blocked();
    return oris_copy_json(
        std::string("{\"locked\":") + (locked ? "true" : "false") +
        ",\"idle_seconds\":" +
        std::to_string(static_cast<double>(idle) / 1000.0) +
        ",\"input_source_pid\":-1,\"input_is_synthetic\":false,\"input_origin_"
        "known\":false," +
        "\"accessibility\":true,\"input_monitoring\":true,\"input_tap_"
        "active\":" +
        (available ? "true" : "false") +
        ",\"session_observer_active\":" + (observerReady ? "true" : "false") +
        ",\"microphone_busy\":false,\"microphone_status\":\"unsupported\"," +
        "\"microphone_detail\":\"Meeting detection is not available on "
        "Windows\"}");
}

// The caller owns the copied output and must release it with oris_win_free.
extern "C" int oris_win_protect(const unsigned char *bytes, int length,
                                int decrypt, unsigned char **output,
                                int *outputLength) {
    if (!bytes || length <= 0 || length > 65536 || !output || !outputLength)
        return ERROR_INVALID_PARAMETER;
    *output = nullptr;
    *outputLength = 0;
    DATA_BLOB input{static_cast<DWORD>(length), const_cast<BYTE *>(bytes)},
        protectedData{};
    BOOL ok =
        decrypt ? CryptUnprotectData(&input, nullptr, nullptr, nullptr, nullptr,
                                     CRYPTPROTECT_UI_FORBIDDEN, &protectedData)
                : CryptProtectData(&input, L"ORIS local credential", nullptr,
                                   nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN,
                                   &protectedData);
    if (!ok)
        return static_cast<int>(GetLastError());
    auto copy = static_cast<unsigned char *>(std::malloc(protectedData.cbData));
    if (copy) {
        std::memcpy(copy, protectedData.pbData, protectedData.cbData);
        *output = copy;
        *outputLength = static_cast<int>(protectedData.cbData);
    }
    SecureZeroMemory(protectedData.pbData, protectedData.cbData);
    LocalFree(protectedData.pbData);
    return copy ? 0 : ERROR_NOT_ENOUGH_MEMORY;
}

extern "C" char *oris_win_choose_script(const wchar_t *title) {
    HRESULT initialized = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED |
                                                      COINIT_DISABLE_OLE1DDE);
    if (FAILED(initialized))
        return oris_copy_json(
            "{\"error\":\"File dialog must run on its own UI thread\"}");
    std::string result = "{\"path\":null}";
    {
        Microsoft::WRL::ComPtr<IFileOpenDialog> dialog;
        HRESULT hr =
            CoCreateInstance(CLSID_FileOpenDialog, nullptr,
                             CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&dialog));
        if (SUCCEEDED(hr)) {
            dialog->SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST |
                               FOS_FORCEFILESYSTEM);
            dialog->SetTitle(title);
            hr = dialog->Show(nullptr);
            if (SUCCEEDED(hr)) {
                Microsoft::WRL::ComPtr<IShellItem> item;
                if (SUCCEEDED(dialog->GetResult(&item))) {
                    PWSTR path = nullptr;
                    if (SUCCEEDED(
                            item->GetDisplayName(SIGDN_FILESYSPATH, &path))) {
                        result =
                            "{\"path\":" + oris_json_string(oris_utf8(path)) +
                            "}";
                        CoTaskMemFree(path);
                    }
                }
            } else if (hr != HRESULT_FROM_WIN32(ERROR_CANCELLED))
                result = "{\"error\":\"Could not open file chooser\"}";
        } else
            result = "{\"error\":\"Could not create file chooser\"}";
    }
    CoUninitialize();
    return oris_copy_json(result);
}

// The process must have been created suspended. Assign before resuming so even
// the first descendant belongs to a kill-on-close job.
extern "C" void *oris_win_attach_child_job(unsigned long pid, int *error) {
    *error = 0;
    HANDLE job = CreateJobObjectW(nullptr, nullptr);
    if (!job) {
        *error = static_cast<int>(GetLastError());
        return nullptr;
    }
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if (!SetInformationJobObject(job, JobObjectExtendedLimitInformation,
                                 &limits, sizeof(limits))) {
        *error = static_cast<int>(GetLastError());
        CloseHandle(job);
        return nullptr;
    }
    HANDLE process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE |
                                     PROCESS_QUERY_LIMITED_INFORMATION,
                                 FALSE, pid);
    if (!process) {
        *error = static_cast<int>(GetLastError());
        CloseHandle(job);
        return nullptr;
    }
    BOOL assigned = AssignProcessToJobObject(job, process);
    DWORD assignmentError = assigned ? ERROR_SUCCESS : GetLastError();
    CloseHandle(process);
    if (!assigned) {
        *error = static_cast<int>(assignmentError);
        CloseHandle(job);
        return nullptr;
    }
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    bool resumed = false;
    if (snapshot != INVALID_HANDLE_VALUE) {
        THREADENTRY32 entry{};
        entry.dwSize = sizeof(entry);
        if (Thread32First(snapshot, &entry))
            do {
                if (entry.th32OwnerProcessID == pid) {
                    HANDLE thread = OpenThread(THREAD_SUSPEND_RESUME, FALSE,
                                               entry.th32ThreadID);
                    if (thread) {
                        resumed =
                            ResumeThread(thread) != static_cast<DWORD>(-1);
                        CloseHandle(thread);
                    }
                    break;
                }
            } while (Thread32Next(snapshot, &entry));
        CloseHandle(snapshot);
    }
    if (!resumed) {
        *error = ERROR_INVALID_HANDLE;
        CloseHandle(job);
        return nullptr;
    }
    return job;
}
extern "C" void oris_win_close_child_job(void *handle) {
    if (handle)
        CloseHandle(handle);
}
