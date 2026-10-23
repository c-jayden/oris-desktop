// UserNotificationListener requires package identity and explicit user consent.
#include "WindowsSupport.h"
#include <appmodel.h>
#include <roapi.h>
#include <winrt/Windows.ApplicationModel.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.UI.Notifications.h>
#include <winrt/Windows.UI.Notifications.Management.h>
#include <atomic>
#include <chrono>
#include <mutex>

using namespace winrt::Windows::Foundation;
using namespace winrt::Windows::UI::Notifications;
using namespace winrt::Windows::UI::Notifications::Management;
namespace {
std::atomic<bool> requesting{false};
std::mutex requestMutex;
IAsyncOperation<UserNotificationListenerAccessStatus> pendingRequest{nullptr};
struct Apartment {
    HRESULT status;
    explicit Apartment(DWORD mode = COINIT_MULTITHREADED)
        : status(RoInitialize(mode == COINIT_APARTMENTTHREADED
                                  ? RO_INIT_SINGLETHREADED
                                  : RO_INIT_MULTITHREADED)) {
        if (FAILED(status) && status != RPC_E_CHANGED_MODE)
            winrt::throw_hresult(status);
    }
    ~Apartment() {
        if (SUCCEEDED(status))
            RoUninitialize();
    }
};
bool packaged() {
    UINT32 size = 0;
    return GetCurrentPackageFullName(&size, nullptr) ==
           ERROR_INSUFFICIENT_BUFFER;
}
std::string status_json(const char *status, const char *detail,
                        bool available) {
    return "{\"available\":" + std::string(available ? "true" : "false") +
           ",\"status\":" + oris_json_string(status) +
           ",\"state\":" + oris_json_string(status) +
           ",\"detail\":" + oris_json_string(detail) +
           ",\"message\":" + oris_json_string(detail) +
           ",\"database\":false,\"accessibility\":false,\"full_disk_access\":"
           "false,\"apps\":[]}";
}
} // namespace

extern "C" char *oris_win_notifications_status() {
    if (!packaged())
        return oris_copy_json(
            status_json("package_identity_required",
                        "Install the signed Windows identity package to enable "
                        "notification listening.",
                        false));
    try {
        Apartment apartment;
        auto access = UserNotificationListener::Current().GetAccessStatus();
        if (access == UserNotificationListenerAccessStatus::Allowed)
            return oris_copy_json(
                status_json("available",
                            "Notification listening is authorized; collection "
                            "only runs while enabled.",
                            true));
        if (access == UserNotificationListenerAccessStatus::Denied)
            return oris_copy_json(
                status_json("denied",
                            "Notification access is denied. Enable ORIS in "
                            "Windows notification privacy settings.",
                            false));
        return oris_copy_json(status_json(
            "unknown",
            requesting ? "Waiting for notification access approval."
                       : "Enable notification access to collect notifications.",
            false));
    } catch (...) {
        return oris_copy_json(status_json(
            "unknown", "Windows notification access could not be checked.",
            false));
    }
}

// Call from the application's UI thread. Completion does not block that thread.
extern "C" int oris_win_notifications_request() {
    if (!packaged())
        return APPMODEL_ERROR_NO_PACKAGE;
    if (requesting.exchange(true))
        return 0;
    try {
        Apartment apartment(COINIT_APARTMENTTHREADED);
        auto operation =
            UserNotificationListener::Current().RequestAccessAsync();
        {
            std::lock_guard<std::mutex> lock(requestMutex);
            pendingRequest = operation;
        }
        operation.Completed(
            [](auto const &operation, AsyncStatus status) noexcept {
                // Access is checked on every later collection, including
                // revocation.
                try {
                    if (status == AsyncStatus::Completed)
                        (void)operation.GetResults();
                } catch (...) {
                }
                {
                    std::lock_guard<std::mutex> lock(requestMutex);
                    pendingRequest = nullptr;
                }
                requesting = false;
            });
        return 0;
    } catch (const winrt::hresult_error &error) {
        requesting = false;
        return error.code().value;
    } catch (...) {
        requesting = false;
        return static_cast<int>(E_FAIL);
    }
}

extern "C" char *oris_win_notifications_collect(long long since) {
    if (!packaged())
        return oris_copy_json("{\"error\":\"package_identity_required\"}");
    try {
        Apartment apartment;
        auto listener = UserNotificationListener::Current();
        if (listener.GetAccessStatus() !=
            UserNotificationListenerAccessStatus::Allowed)
            return oris_copy_json(
                "{\"error\":\"notification_permission_required\"}");
        auto operation =
            listener.GetNotificationsAsync(NotificationKinds::Toast);
        if (operation.wait_for(std::chrono::seconds(8)) !=
            AsyncStatus::Completed) {
            operation.Cancel();
            return oris_copy_json(
                "{\"error\":\"Notification synchronization timed out\"}");
        }
        auto notifications = operation.GetResults();
        // Windows may return an empty list on revocation instead of an error.
        if (listener.GetAccessStatus() !=
            UserNotificationListenerAccessStatus::Allowed)
            return oris_copy_json(
                "{\"error\":\"notification_permission_required\"}");
        std::string result = "[";
        bool first = true;
        for (auto const &notification : notifications) {
            try {
                long long timestamp =
                    notification.CreationTime().time_since_epoch().count() /
                        10000 -
                    11644473600000LL;
                if (timestamp < since)
                    continue;
                auto binding = notification.Notification().Visual().GetBinding(
                    KnownNotificationBindings::ToastGeneric());
                if (!binding)
                    continue;
                std::string title, body;
                bool initial = true;
                for (auto const &element : binding.GetTextElements()) {
                    auto text = winrt::to_string(element.Text());
                    if (initial) {
                        title = text;
                        initial = false;
                    } else {
                        if (!body.empty())
                            body += '\n';
                        body += text;
                    }
                }
                if (title.empty() && body.empty())
                    continue;
                std::string app = "unknown:windows",
                            name = "Unknown application";
                try {
                    auto info = notification.AppInfo();
                    if (info) {
                        app = winrt::to_string(info.AppUserModelId());
                        name =
                            winrt::to_string(info.DisplayInfo().DisplayName());
                    }
                    if (app.empty())
                        app = "unknown:windows";
                } catch (...) {
                }
                std::string id = "windows-" + app + ":" +
                                 std::to_string(notification.Id()) + ":" +
                                 std::to_string(timestamp);
                if (!first)
                    result += ',';
                first = false;
                result += "{\"id\":" + oris_json_string(id) +
                          ",\"source\":" + oris_json_string(app) +
                          ",\"title\":" + oris_json_string(title) +
                          ",\"body\":" + oris_json_string(body) +
                          ",\"timestamp\":" + std::to_string(timestamp) +
                          ",\"app_name\":" + oris_json_string(name) + "}";
            } catch (...) { /* One malformed or unavailable app must not hide
                               other notifications. */
            }
        }
        return oris_copy_json(result + ']');
    } catch (const winrt::hresult_error &error) {
        return oris_copy_json(
            "{\"error\":\"Windows notification synchronization failed (code " +
            std::to_string(error.code().value) + ")\"}");
    } catch (...) {
        return oris_copy_json(
            "{\"error\":\"Windows notification synchronization failed\"}");
    }
}
