// Non-activating native Win32 floating overlays for ORIS:
// 1. Live speech & pure-subtitle floating caption capsule (parity with CaptionHud.swift)
// 2. Verification-code alert panel with auto-copy & expiry wipe (parity with CodeAlert.swift)
// Runs on a dedicated lightweight Win32 UI thread inside oris-service so overlays
// work even when the Tauri GUI window is closed, and never steal keyboard focus.
#include "WindowsSupport.h"
#include <dwmapi.h>
#include <commctrl.h>
#include <richedit.h>
#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

extern "C" int oris_win_blocked();

namespace {

using CaptionActionCallback = void (*)(const char *action, const char *id);

constexpr UINT kMsgShowCaption = WM_APP + 101;
constexpr UINT kMsgFinishCaption = WM_APP + 106;
constexpr UINT kMsgHideCaption = WM_APP + 102;
constexpr UINT kMsgShowCodeAlert = WM_APP + 103;
constexpr UINT kMsgRefreshLabels = WM_APP + 104;
constexpr UINT kMsgHideCodeAlert = WM_APP + 105;
constexpr UINT_PTR kTimerCaptionDismiss = 1;
constexpr UINT_PTR kTimerCaptionGuard = 2;
constexpr UINT_PTR kTimerCodeExpiry = 3;
constexpr UINT_PTR kTimerCodeGuard = 4;
constexpr UINT_PTR kTimerClipboardExpiry = 5;

constexpr COLORREF kColBg = RGB(33, 32, 40);
constexpr COLORREF kColBorder = RGB(92, 84, 107);
constexpr COLORREF kColFg = RGB(242, 240, 250);
constexpr COLORREF kColSecondary = RGB(184, 176, 201);
constexpr COLORREF kColAccent = RGB(209, 173, 247);
constexpr COLORREF kColAccentHover = RGB(224, 196, 252);
constexpr COLORREF kColInk = RGB(33, 20, 48);
constexpr COLORREF kColPill = RGB(61, 54, 77);
constexpr COLORREF kColPillHover = RGB(82, 73, 104);
constexpr COLORREF kColSuccess = RGB(125, 227, 163);
constexpr COLORREF kColFailure = RGB(255, 156, 161);

struct OverlayLabels {
    std::wstring skip = L"跳过";
    std::wstring handled = L"已处理";
    std::wstring snooze = L"延后 10 分钟";
    std::wstring closeTip = L"关闭";
    std::wstring copyBtn = L"复制";
    std::wstring copiedStatus = L"已复制到剪贴板";
    std::wstring copyFailedStatus = L"复制失败，请重试";
    std::wstring codeFromPrefix = L"来自 ";
    std::wstring codeFromSuffix = L" · 验证码";
    std::wstring defaultSource = L"邮件";
    std::wstring defaultPurpose = L"身份验证";
};

struct CaptionPayload {
    std::string id;
    std::wstring source;
    std::wstring text;
    std::wstring notice;
    bool subtitleOnly = false;
    bool isReminder = false;
    unsigned long long durationMs = 0;
};

struct CodePayload {
    std::string id;
    std::wstring source;
    std::wstring subject;
    std::wstring code;
    long long expiresAtMs = 0;
};

struct ButtonHit {
    RECT rect{};
    std::string action;
    std::wstring label;
    bool primary = false;
};

std::mutex stateMutex;
OverlayLabels sharedLabels;
CaptionPayload pendingCaption;
std::deque<CodePayload> pendingCodes;
std::atomic<CaptionActionCallback> captionCallback{nullptr};
std::atomic<bool> smsCodesAllowed{true};

std::once_flag uiThreadOnce;
std::mutex uiReadyMutex;
std::condition_variable uiReadyCv;
bool uiThreadReady = false;
HWND captionHwnd = nullptr;
HWND captionBackdrop = nullptr;
HWND codeHwnd = nullptr;

// UI-thread-only state
CaptionPayload activeCaption;
std::vector<ButtonHit> captionButtons;
int captionHoverIndex = -1;
bool captionMouseInside = false;
unsigned long long captionRemainingMs = 0;
DWORD captionTimerStartTick = 0;
DWORD captionBorn = 0;
bool captionEditing = false;
bool captionPinned = false;
HWND captionBody = nullptr, captionChoices = nullptr;
std::vector<LONG> captionOffsets;
size_t captionSolid = 0;
std::string finishedCaptionId;

void caption_color(LONG start, LONG end, COLORREF color) {
    CHARRANGE range{start, end};
    SendMessageW(captionBody, EM_EXSETSEL, 0, reinterpret_cast<LPARAM>(&range));
    CHARFORMAT2W format{};
    format.cbSize = sizeof(format);
    format.dwMask = CFM_COLOR;
    format.crTextColor = color;
    SendMessageW(captionBody, EM_SETCHARFORMAT, SCF_SELECTION,
                 reinterpret_cast<LPARAM>(&format));
}

void update_caption_text(DWORD age) {
    if (captionOffsets.size() < 2 || captionSolid + 1 >= captionOffsets.size())
        return;
    const double step = std::min(42.0, 3000.0 / (captionOffsets.size() - 1));
    POINT scroll{};
    SendMessageW(captionBody, EM_GETSCROLLPOS, 0,
                 reinterpret_cast<LPARAM>(&scroll));
    SendMessageW(captionBody, WM_SETREDRAW, FALSE, 0);
    const size_t end = std::min(captionOffsets.size() - 1,
                                static_cast<size_t>(age / step) + 1);
    // Batch adjacent characters at the same opacity to bound work for long
    // messages.
    for (size_t i = captionSolid; i < end;) {
        const int shade =
            std::clamp(static_cast<int>((age - i * step) / 180.0 * 16), 0, 16);
        size_t j = i + 1;
        while (j < end &&
               std::clamp(static_cast<int>((age - j * step) / 180.0 * 16), 0,
                          16) == shade)
            ++j;
        auto blend = [shade](int a, int b) {
            return (a * (16 - shade) + b * shade) / 16;
        };
        caption_color(captionOffsets[i], captionOffsets[j],
                      RGB(blend(33, 242), blend(32, 240), blend(40, 250)));
        if (shade == 16)
            captionSolid = j;
        i = j;
    }
    SendMessageW(captionBody, EM_SETSCROLLPOS, 0,
                 reinterpret_cast<LPARAM>(&scroll));
    SendMessageW(captionBody, WM_SETREDRAW, TRUE, 0);
    InvalidateRect(captionBody, nullptr, FALSE);
}

CodePayload activeCode;
std::vector<ButtonHit> codeButtons;
int codeHoverIndex = -1;
bool codeCopied = false;
DWORD codeClipboardSeq = 0;
long long codeClipboardExpiresAtMs = 0;
std::wstring codeStatusText;

HFONT fontRegular = nullptr;
HFONT fontMedium = nullptr;
HFONT fontSmall = nullptr;
HFONT fontCode = nullptr;

long long epoch_now_ms() {
    return std::chrono::duration_cast<std::chrono::milliseconds>(
               std::chrono::system_clock::now().time_since_epoch())
        .count();
}

void wipe_wstring(std::wstring &value) {
    if (!value.empty()) {
        SecureZeroMemory(value.data(), value.size() * sizeof(wchar_t));
        value.clear();
    }
}

void apply_rounded_corners(HWND hwnd, int width, int height, int radius) {
    // Win11 native rounded corners when available.
    constexpr DWORD kDwmwaWindowCornerPreference = 33;
    constexpr DWORD kDwmwcpRound = 2;
    DWORD pref = kDwmwcpRound;
    DwmSetWindowAttribute(hwnd, kDwmwaWindowCornerPreference, &pref, sizeof(pref));
    // Fallback region clipping ensures rounded corners on Windows 10 too.
    HRGN rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, radius * 2, radius * 2);
    if (rgn) {
        SetWindowRgn(hwnd, rgn, TRUE);
    }
}

RECT active_monitor_work_area() {
    POINT pt{};
    GetCursorPos(&pt);
    HMONITOR monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    MONITORINFO info{sizeof(MONITORINFO)};
    if (monitor && GetMonitorInfoW(monitor, &info)) {
        return info.rcWork;
    }
    RECT fallback{0, 0, 1280, 800};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &fallback, 0);
    return fallback;
}

HGLOBAL alloc_dword_global(DWORD value) {
    HGLOBAL mem = GlobalAlloc(GMEM_MOVEABLE, sizeof(DWORD));
    if (!mem)
        return nullptr;
    void *dst = GlobalLock(mem);
    if (!dst) {
        GlobalFree(mem);
        return nullptr;
    }
    std::memcpy(dst, &value, sizeof(DWORD));
    GlobalUnlock(mem);
    return mem;
}

bool write_clipboard_text(HWND owner, const std::wstring &value) {
    if (!owner || value.empty())
        return false;
    // Prepare global buffers before opening or emptying the clipboard so an
    // allocation failure never wipes existing user clipboard contents.
    SIZE_T bytes = (value.size() + 1) * sizeof(wchar_t);
    HGLOBAL textMem = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if (!textMem)
        return false;
    void *dst = GlobalLock(textMem);
    if (!dst) {
        GlobalFree(textMem);
        return false;
    }
    std::memcpy(dst, value.c_str(), bytes);
    GlobalUnlock(textMem);

    HGLOBAL excludeMonitorMem = alloc_dword_global(1);
    HGLOBAL noHistoryMem = alloc_dword_global(0);
    HGLOBAL noCloudMem = alloc_dword_global(0);

    if (!OpenClipboard(owner)) {
        GlobalFree(textMem);
        if (excludeMonitorMem)
            GlobalFree(excludeMonitorMem);
        if (noHistoryMem)
            GlobalFree(noHistoryMem);
        if (noCloudMem)
            GlobalFree(noCloudMem);
        return false;
    }

    bool ok = false;
    if (EmptyClipboard()) {
        if (SetClipboardData(CF_UNICODETEXT, textMem) != nullptr) {
            ok = true;
            textMem = nullptr;
            // Exclude verification codes from Windows Clipboard History, Cloud Sync,
            // and clipboard monitors per Microsoft Clipboard Formats guidance.
            UINT cfExcludeMonitor = RegisterClipboardFormatW(
                L"ExcludeClipboardContentFromMonitorProcessing");
            UINT cfCanHistory =
                RegisterClipboardFormatW(L"CanIncludeInClipboardHistory");
            UINT cfCanCloud =
                RegisterClipboardFormatW(L"CanUploadToCloudClipboard");
            if (cfExcludeMonitor && excludeMonitorMem &&
                SetClipboardData(cfExcludeMonitor, excludeMonitorMem) != nullptr) {
                excludeMonitorMem = nullptr;
            }
            if (cfCanHistory && noHistoryMem &&
                SetClipboardData(cfCanHistory, noHistoryMem) != nullptr) {
                noHistoryMem = nullptr;
            }
            if (cfCanCloud && noCloudMem &&
                SetClipboardData(cfCanCloud, noCloudMem) != nullptr) {
                noCloudMem = nullptr;
            }
        }
    }
    if (textMem)
        GlobalFree(textMem);
    if (excludeMonitorMem)
        GlobalFree(excludeMonitorMem);
    if (noHistoryMem)
        GlobalFree(noHistoryMem);
    if (noCloudMem)
        GlobalFree(noCloudMem);
    CloseClipboard();
    if (ok) {
        codeClipboardSeq = GetClipboardSequenceNumber();
    }
    return ok;
}

void clear_own_clipboard(HWND owner) {
    if (!owner || codeClipboardSeq == 0)
        return;
    if (GetClipboardSequenceNumber() != codeClipboardSeq) {
        codeClipboardSeq = 0;
        codeClipboardExpiresAtMs = 0;
        KillTimer(owner, kTimerClipboardExpiry);
        return;
    }
    // Acquire the clipboard lock BEFORE verifying sequence/owner so a concurrent copy
    // by the user between check and EmptyClipboard can never be erased.
    if (!OpenClipboard(owner)) {
        return;
    }
    if (GetClipboardSequenceNumber() == codeClipboardSeq &&
        GetClipboardOwner() == owner) {
        EmptyClipboard();
    }
    CloseClipboard();
    codeClipboardSeq = 0;
    codeClipboardExpiresAtMs = 0;
    KillTimer(owner, kTimerClipboardExpiry);
}

void arm_clipboard_expiry(HWND owner, long long expiresAtMs) {
    if (!owner || codeClipboardSeq == 0)
        return;
    codeClipboardExpiresAtMs = expiresAtMs;
    long long remaining = expiresAtMs - epoch_now_ms();
    SetTimer(owner, kTimerClipboardExpiry,
             static_cast<UINT>(std::clamp<long long>(remaining, 1000, 600000)),
             nullptr);
    SetTimer(owner, kTimerCodeGuard, 500, nullptr);
}

void draw_round_rect(HDC hdc, const RECT &r, int radius, COLORREF fill,
                     COLORREF stroke, bool hasStroke) {
    HBRUSH brush = CreateSolidBrush(fill);
    HPEN pen = hasStroke ? CreatePen(PS_SOLID, 1, stroke)
                         : static_cast<HPEN>(GetStockObject(NULL_PEN));
    HGDIOBJ oldBrush = SelectObject(hdc, brush);
    HGDIOBJ oldPen = SelectObject(hdc, pen);
    RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
    SelectObject(hdc, oldPen);
    SelectObject(hdc, oldBrush);
    if (hasStroke)
        DeleteObject(pen);
    DeleteObject(brush);
}

int measure_wrapped_height(HDC hdc, HFONT font, const std::wstring &text,
                           int width, int minH, int maxH) {
    if (text.empty())
        return minH;
    HGDIOBJ old = SelectObject(hdc, font);
    RECT rc{0, 0, std::max(1, width), 0};
    DrawTextW(hdc, text.c_str(), static_cast<int>(text.size()), &rc,
              DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
    SelectObject(hdc, old);
    int h = rc.bottom - rc.top + 4;
    return std::clamp(h, minH, maxH);
}

void hide_caption_ui() {
    if (!captionHwnd)
        return;
    KillTimer(captionHwnd, kTimerCaptionDismiss);
    KillTimer(captionHwnd, kTimerCaptionGuard);
    captionRemainingMs = 0;
    captionMouseInside = false;
    captionHoverIndex = -1;
    ShowWindow(captionHwnd, SW_HIDE);
    if (captionBackdrop) ShowWindow(captionBackdrop, SW_HIDE);
}

void layout_caption_window(int &outWidth, int &outHeight) {
    OverlayLabels labels;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        labels = sharedLabels;
    }
    RECT work = active_monitor_work_area();
    int workW = work.right - work.left;
    int workH = work.bottom - work.top;
    int width = std::min(480, std::max(280, workW - 32));
    int contentW = std::max(1, width - 32);

    HDC hdc = GetDC(captionHwnd);
    int bodyH =
        measure_wrapped_height(hdc, fontRegular, activeCaption.text,
                               contentW - GetSystemMetrics(SM_CXVSCROLL), 24,
                               std::clamp(workH - 190, 48, 260));

    captionButtons.clear();
    // Close X button top-right
    captionButtons.push_back(
        ButtonHit{RECT{width - 40, 8, width - 12, 36}, "close", L"×", false});

    int nextY = 36;
    if (!activeCaption.notice.empty()) {
        nextY += 20;
    }
    nextY += 8 + bodyH + 12;

    int x = 16;
    auto addPill = [&](const std::string &action, const std::wstring &label) {
        SIZE sz{60, 22};
        if (hdc) {
            HGDIOBJ old = SelectObject(hdc, fontSmall);
            GetTextExtentPoint32W(hdc, label.c_str(),
                                  static_cast<int>(label.size()), &sz);
            SelectObject(hdc, old);
        }
        int btnW = std::max(60, static_cast<int>(sz.cx) + 20);
        captionButtons.push_back(
            ButtonHit{RECT{x, nextY, x + btnW, nextY + 26}, action, label, false});
        x += btnW + 8;
    };
    bool en = labels.skip == L"Skip";
    if (captionEditing) {
        x = width - 156;
        addPill("cancel", en ? L"Cancel" : L"取消");
        addPill("confirm", en ? L"Confirm" : L"确定");
    } else {
        addPill("later", en ? L"Remind me later" : L"稍后提醒我");
        x = width - 160;
        addPill("skip", labels.skip);
        addPill("handled", labels.handled);
    }
    MoveWindow(captionBody, 16, nextY - bodyH - 12, contentW, bodyH, TRUE);
    MoveWindow(captionChoices, 16, nextY, 106, 140, TRUE);
    ShowWindow(captionChoices, captionEditing ? SW_SHOWNA : SW_HIDE);
    if (hdc)
        ReleaseDC(captionHwnd, hdc);

    outWidth = width;
    outHeight = std::min(nextY + 26 + 14, std::max(108, workH - 64));
}

void present_caption_ui() {
    if (!captionHwnd)
        return;
    if (oris_win_blocked()) {
        hide_caption_ui();
        return;
    }
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        activeCaption = pendingCaption;
    }
    KillTimer(captionHwnd, kTimerCaptionDismiss);
    captionMouseInside = false;
    captionHoverIndex = -1;

    captionEditing = false;
    captionPinned = false;
    captionSolid = 0;
    captionOffsets.clear();
    captionOffsets.push_back(0);
    std::wstring body;
    for (size_t i = 0; i < activeCaption.text.size(); ++i) {
        wchar_t ch = activeCaption.text[i];
        if (ch == L'\r' && i + 1 < activeCaption.text.size() &&
            activeCaption.text[i + 1] == L'\n')
            continue;
        body.push_back(ch == L'\n' ? L'\r' : ch);
        if (IS_HIGH_SURROGATE(ch) && i + 1 < activeCaption.text.size() &&
            IS_LOW_SURROGATE(activeCaption.text[i + 1]))
            body.push_back(activeCaption.text[++i]);
        captionOffsets.push_back(static_cast<LONG>(body.size()));
    }
    SetWindowTextW(captionBody, body.c_str());
    caption_color(0, -1, kColBg);
    SendMessageW(captionBody, EM_SETSEL, 0, 0);
    SendMessageW(captionBody, EM_HIDESELECTION, TRUE, 0);
    SendMessageW(captionChoices, CB_RESETCONTENT, 0, 0);
    bool en;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        en = sharedLabels.skip == L"Skip";
    }
    for (const auto label :
         {en ? L"In 5 minutes" : L"5 分钟后",
          en ? L"In 10 minutes" : L"10 分钟后",
          en ? L"In 30 minutes" : L"30 分钟后", en ? L"Custom" : L"自定义"})
        SendMessageW(captionChoices, CB_ADDSTRING, 0,
                     reinterpret_cast<LPARAM>(label));
    SendMessageW(captionChoices, CB_SETCURSEL, 0, 0);
    captionBorn = captionTimerStartTick = GetTickCount();
    captionRemainingMs = 0;
    SetLayeredWindowAttributes(captionHwnd, 0, 0, LWA_ALPHA);
    int width = 480;
    int height = 128;
    layout_caption_window(width, height);

    RECT work = active_monitor_work_area();
    int x = work.left + (work.right - work.left - width) / 2;
    int y = work.bottom - height - 34;

    if (captionBackdrop) {
        SetWindowPos(captionBackdrop, HWND_TOPMOST, x, y, width, height,
                     SWP_NOACTIVATE | SWP_HIDEWINDOW);
        apply_rounded_corners(captionBackdrop, width, height, 14);
    }
    SetWindowPos(captionHwnd, HWND_TOPMOST, x, y, width, height,
                 SWP_NOACTIVATE | SWP_SHOWWINDOW);
    apply_rounded_corners(captionHwnd, width, height, 14);
    InvalidateRect(captionHwnd, nullptr, TRUE);

    SetTimer(captionHwnd, kTimerCaptionGuard, 500, nullptr);
    SetTimer(captionHwnd, kTimerCaptionDismiss, 32, nullptr);
}

void draw_caption(HDC mem, const RECT &client) {
    SetDCBrushColor(mem, kColBg);
    FillRect(mem, &client, static_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
    SetBkMode(mem, TRANSPARENT);

    // Source label
    HGDIOBJ oldFont = SelectObject(mem, fontMedium);
    SetTextColor(mem, kColAccent);
    RECT srcRc{16, 14, client.right - 42, 34};
    std::wstring src = activeCaption.source.empty() ? L"ORIS" : activeCaption.source;
    DrawTextW(mem, src.c_str(), static_cast<int>(src.size()), &srcRc,
              DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

    int nextY = 36;
    if (!activeCaption.notice.empty()) {
        SelectObject(mem, fontSmall);
        SetTextColor(mem, kColSecondary);
        RECT noticeRc{16, nextY, client.right - 16, nextY + 18};
        DrawTextW(mem, activeCaption.notice.c_str(),
                  static_cast<int>(activeCaption.notice.size()), &noticeRc,
                  DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        nextY += 20;
    }
    nextY += 6;

    // Buttons
    for (size_t i = 0; i < captionButtons.size(); ++i) {
        const auto &btn = captionButtons[i];
        bool hovered = (static_cast<int>(i) == captionHoverIndex);
        if (btn.action == "close") {
            RECT disk = btn.rect;
            InflateRect(&disk, -3, -3);
            draw_round_rect(mem, disk, 11, hovered ? RGB(88, 87, 97) : RGB(64, 63, 71), 0, false);
            const int cx = (btn.rect.left + btn.rect.right) / 2;
            const int cy = (btn.rect.top + btn.rect.bottom) / 2;
            HPEN pen = CreatePen(PS_SOLID, 2, RGB(255, 255, 255));
            HGDIOBJ old = SelectObject(mem, pen);
            MoveToEx(mem, cx-5, cy-5, nullptr); LineTo(mem, cx+6, cy+6);
            MoveToEx(mem, cx-5, cy+5, nullptr); LineTo(mem, cx+6, cy-6);
            SelectObject(mem, old); DeleteObject(pen);
        } else {
            draw_round_rect(mem, btn.rect, 7, hovered ? RGB(85, 83, 94) : RGB(58, 57, 65), 0, false);
            SelectObject(mem, fontSmall);
            SetTextColor(mem, kColFg);
            RECT r = btn.rect;
            DrawTextW(mem, btn.label.c_str(), static_cast<int>(btn.label.size()), &r,
                      DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
    }

    if (captionRemainingMs && !captionButtons.empty()) {
        RECT r = captionButtons.front().rect;
        HPEN ring = CreatePen(PS_SOLID, 2, kColAccent);
        HGDIOBJ prev = SelectObject(mem, ring);
        const int cx = (r.left + r.right) / 2, cy = (r.top + r.bottom) / 2;
        MoveToEx(mem, cx, cy - 11, nullptr);
        AngleArc(mem, cx, cy, 11, 90,
                 static_cast<float>(-360.0 * captionRemainingMs / 5000));
        SelectObject(mem, prev);
        DeleteObject(ring);
    }
    SelectObject(mem, oldFont);
}

void paint_caption(HWND hwnd) {
    PAINTSTRUCT ps{};
    HDC hdc = BeginPaint(hwnd, &ps);
    RECT client{};
    GetClientRect(hwnd, &client);

    HDC mem = CreateCompatibleDC(hdc);
    HBITMAP bmp = CreateCompatibleBitmap(hdc, client.right, client.bottom);
    HGDIOBJ oldBmp = SelectObject(mem, bmp);

    draw_caption(mem, client);
    BitBlt(hdc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, oldBmp);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

LRESULT CALLBACK caption_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case WM_SETCURSOR: {
        POINT pt{};
        GetCursorPos(&pt);
        ScreenToClient(hwnd, &pt);
        if (reinterpret_cast<HWND>(wp) == captionChoices ||
            std::any_of(captionButtons.begin(), captionButtons.end(),
                        [&pt](const ButtonHit &b){ return PtInRect(&b.rect, pt); })) {
            SetCursor(LoadCursorW(nullptr, MAKEINTRESOURCEW(32649)));
            return TRUE;
        }
        break;
    }
    case WM_MOUSEACTIVATE:
        return captionEditing ? MA_ACTIVATE : MA_NOACTIVATE;
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        paint_caption(hwnd);
        return 0;
    case WM_MOUSEMOVE: {
        POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
        if (!captionMouseInside) {
            captionMouseInside = true;
            TRACKMOUSEEVENT tme{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd, 0};
            TrackMouseEvent(&tme);
        }
        int nextHover = -1;
        for (size_t i = 0; i < captionButtons.size(); ++i) {
            if (PtInRect(&captionButtons[i].rect, pt)) {
                nextHover = static_cast<int>(i);
                break;
            }
        }
        if (nextHover != captionHoverIndex) {
            captionHoverIndex = nextHover;
            InvalidateRect(hwnd, nullptr, FALSE);
        }
        return 0;
    }
    case WM_MOUSELEAVE:
        captionMouseInside = false;
        if (captionHoverIndex != -1) {
            captionHoverIndex = -1;
            InvalidateRect(hwnd, nullptr, FALSE);
        }
        return 0;
    case WM_LBUTTONUP: {
        POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
        for (const auto &btn : captionButtons) {
            if (PtInRect(&btn.rect, pt)) {
                std::string act = btn.action;
                std::string id = activeCaption.id;
                if (act == "later" || act == "cancel") {
                    captionEditing = act == "later";
                    int w, h;
                    layout_caption_window(w, h);
                    InvalidateRect(hwnd, nullptr, FALSE);
                    return 0;
                }
                if (act == "confirm") {
                    int choice = static_cast<int>(
                        SendMessageW(captionChoices, CB_GETCURSEL, 0, 0));
                    long long at = epoch_now_ms() + (choice == 0   ? 5
                                                     : choice == 1 ? 10
                                                                   : 30) *
                                                        60000;
                    act = choice == 3 ? "choose-reminder-time" : "remind:" + std::to_string(at);
                }
                hide_caption_ui();
                if (auto cb = captionCallback.load()) {
                    cb(act.c_str(), id.c_str());
                }
                break;
            }
        }
        return 0;
    }
    case WM_COMMAND:
        if (reinterpret_cast<HWND>(lp) == captionChoices &&
            HIWORD(wp) == CBN_SELCHANGE) {
            int w, h;
            layout_caption_window(w, h);
        }
        return 0;
    case kMsgFinishCaption: {
        std::lock_guard<std::mutex> lock(stateMutex);
        if (!captionPinned && activeCaption.id == finishedCaptionId && IsWindowVisible(hwnd)) {
            captionRemainingMs = 5000;
            captionTimerStartTick = GetTickCount();
        }
        return 0;
    }
    case WM_TIMER:
        if (wp == kTimerCaptionDismiss) {
            DWORD now = GetTickCount(), age = now - captionBorn;
            const double t = std::min(1.0, age / 480.0);
            if (t == 1.0 && captionBackdrop && !IsWindowVisible(captionBackdrop))
                SetWindowPos(captionBackdrop, hwnd, 0, 0, 0, 0,
                             SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            SetLayeredWindowAttributes(hwnd, 0, static_cast<BYTE>(214 * t * t * (3 - 2 * t)), LWA_ALPHA);
            update_caption_text(age);
            POINT pt{};
            RECT rect{};
            GetCursorPos(&pt);
            GetWindowRect(hwnd, &rect);
            if (!captionPinned && PtInRect(&rect, pt)) {
                captionPinned = true;
                captionRemainingMs = 0;
                InvalidateRect(hwnd, nullptr, FALSE);
            }
            if (activeCaption.subtitleOnly && activeCaption.durationMs && !captionPinned &&
                !captionRemainingMs && age >= activeCaption.durationMs) {
                captionRemainingMs = 5000;
                captionTimerStartTick = now;
            }
            if (captionRemainingMs) {
                DWORD elapsed = now - captionTimerStartTick;
                if (!PtInRect(&rect, pt) && !captionEditing) {
                    if (elapsed >= captionRemainingMs)
                        hide_caption_ui();
                    else
                        captionRemainingMs -= elapsed;
                }
                InvalidateRect(hwnd, nullptr, FALSE);
            }
            captionTimerStartTick = now;
        } else if (wp == kTimerCaptionGuard && oris_win_blocked()) {
            hide_caption_ui();
        }
        return 0;
    case kMsgShowCaption:
        present_caption_ui();
        return 0;
    case kMsgHideCaption:
        hide_caption_ui();
        return 0;
    case kMsgRefreshLabels:
        if (IsWindowVisible(hwnd)) {
            int w = 480, h = 128;
            layout_caption_window(w, h);
            InvalidateRect(hwnd, nullptr, TRUE);
        }
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

void wipe_pending_codes_locked() {
    for (auto &item : pendingCodes) {
        wipe_wstring(item.code);
    }
    pendingCodes.clear();
}

void hide_code_alert_ui(bool clearClipboard, bool clearQueue) {
    if (!codeHwnd)
        return;
    KillTimer(codeHwnd, kTimerCodeExpiry);
    if (clearClipboard) {
        clear_own_clipboard(codeHwnd);
    }
    // Keep the guard timer alive while a copied OTP still sits in the clipboard after manual close,
    // so both expiration and screen lock still clear it reliably.
    if (codeClipboardSeq == 0) {
        KillTimer(codeHwnd, kTimerCodeGuard);
    }
    if (clearQueue) {
        std::lock_guard<std::mutex> lock(stateMutex);
        wipe_pending_codes_locked();
    }
    wipe_wstring(activeCode.code);
    activeCode.id.clear();
    codeStatusText.clear();
    codeCopied = false;
    codeHoverIndex = -1;
    ShowWindow(codeHwnd, SW_HIDE);
}

void perform_code_copy() {
    OverlayLabels labels;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        labels = sharedLabels;
    }
    if (oris_win_blocked()) {
        hide_code_alert_ui(true, true);
        return;
    }
    if (activeCode.id.rfind("sms:", 0) == 0 && !smsCodesAllowed.load()) {
        codeCopied = false;
        codeStatusText = labels.copyFailedStatus;
        InvalidateRect(codeHwnd, nullptr, TRUE);
        return;
    }
    codeCopied = write_clipboard_text(codeHwnd, activeCode.code);
    if (codeCopied) {
        arm_clipboard_expiry(codeHwnd, activeCode.expiresAtMs);
    }
    codeStatusText = codeCopied ? labels.copiedStatus : labels.copyFailedStatus;
    InvalidateRect(codeHwnd, nullptr, TRUE);
}

void present_code_alert_ui() {
    if (!codeHwnd)
        return;
    if (oris_win_blocked()) {
        hide_code_alert_ui(true, true);
        return;
    }
    long long now = epoch_now_ms();
    // Preserve an already-visible unexpired code alert; queued alerts display as soon as it closes or expires.
    if (!activeCode.code.empty() && activeCode.expiresAtMs > now &&
        IsWindowVisible(codeHwnd)) {
        return;
    }
    OverlayLabels labels;
    CodePayload next{};
    bool hasNext = false;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        labels = sharedLabels;
        while (!pendingCodes.empty()) {
            CodePayload candidate = std::move(pendingCodes.front());
            pendingCodes.pop_front();
            bool allowed = candidate.id.rfind("sms:", 0) != 0 || smsCodesAllowed.load();
            if (!candidate.code.empty() && allowed && candidate.expiresAtMs > now) {
                next = std::move(candidate);
                hasNext = true;
                break;
            }
            wipe_wstring(candidate.code);
        }
    }
    if (!hasNext) {
        hide_code_alert_ui(false, false);
        return;
    }
    wipe_wstring(activeCode.code);
    activeCode = std::move(next);
    long long remaining = activeCode.expiresAtMs - now;

    RECT work = active_monitor_work_area();
    int width = std::min(384, std::max(260, static_cast<int>(work.right - work.left - 32)));
    int height = 204;
    int x = work.right - width - 16;
    int y = work.top + 16;

    codeButtons.clear();
    codeButtons.push_back(
        ButtonHit{RECT{width - 40, 8, width - 12, 36}, "close", L"×", false});
    codeButtons.push_back(
        ButtonHit{RECT{24, 132, width - 24, 168}, "copy", labels.copyBtn, true});

    codeCopied = write_clipboard_text(codeHwnd, activeCode.code);
    if (codeCopied) {
        arm_clipboard_expiry(codeHwnd, activeCode.expiresAtMs);
    }
    codeStatusText = codeCopied ? labels.copiedStatus : labels.copyFailedStatus;
    codeHoverIndex = -1;

    SetWindowPos(codeHwnd, HWND_TOPMOST, x, y, width, height,
                 SWP_NOACTIVATE | SWP_SHOWWINDOW);
    apply_rounded_corners(codeHwnd, width, height, 12);
    InvalidateRect(codeHwnd, nullptr, TRUE);

    SetTimer(codeHwnd, kTimerCodeGuard, 500, nullptr);
    SetTimer(codeHwnd, kTimerCodeExpiry,
             static_cast<UINT>(std::clamp<long long>(remaining, 1000, 600000)),
             nullptr);
}

void paint_code_alert(HWND hwnd) {
    OverlayLabels labels;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        labels = sharedLabels;
    }
    PAINTSTRUCT ps{};
    HDC hdc = BeginPaint(hwnd, &ps);
    RECT client{};
    GetClientRect(hwnd, &client);

    HDC mem = CreateCompatibleDC(hdc);
    HBITMAP bmp = CreateCompatibleBitmap(hdc, client.right, client.bottom);
    HGDIOBJ oldBmp = SelectObject(mem, bmp);

    draw_round_rect(mem, client, 12, kColBg, kColBorder, true);
    SetBkMode(mem, TRANSPARENT);

    HGDIOBJ oldFont = SelectObject(mem, fontMedium);
    SetTextColor(mem, kColFg);
    std::wstring srcName =
        activeCode.source.empty() ? labels.defaultSource : activeCode.source;
    std::wstring title = labels.codeFromPrefix + srcName + labels.codeFromSuffix;
    RECT titleRc{16, 14, client.right - 42, 34};
    DrawTextW(mem, title.c_str(), static_cast<int>(title.size()), &titleRc,
              DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

    SelectObject(mem, fontSmall);
    SetTextColor(mem, kColSecondary);
    std::wstring purpose =
        activeCode.subject.empty() ? labels.defaultPurpose : activeCode.subject;
    RECT purposeRc{18, 42, client.right - 18, 76};
    DrawTextW(mem, purpose.c_str(), static_cast<int>(purpose.size()), &purposeRc,
              DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX);

    SelectObject(mem, fontCode);
    SetTextColor(mem, kColFg);
    RECT codeRc{18, 78, client.right - 18, 124};
    DrawTextW(mem, activeCode.code.c_str(),
              static_cast<int>(activeCode.code.size()), &codeRc,
              DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

    for (size_t i = 0; i < codeButtons.size(); ++i) {
        const auto &btn = codeButtons[i];
        bool hovered = (static_cast<int>(i) == codeHoverIndex);
        if (btn.primary) {
            draw_round_rect(mem, btn.rect, 9, hovered ? kColAccentHover : kColAccent,
                            kColAccent, false);
            SelectObject(mem, fontMedium);
            SetTextColor(mem, kColInk);
            RECT r = btn.rect;
            DrawTextW(mem, btn.label.c_str(), static_cast<int>(btn.label.size()), &r,
                      DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        } else {
            if (hovered) {
                draw_round_rect(mem, btn.rect, 6, kColPill, kColPill, false);
            }
            SelectObject(mem, fontMedium);
            SetTextColor(mem, hovered ? kColFg : kColSecondary);
            RECT r = btn.rect;
            DrawTextW(mem, btn.label.c_str(), static_cast<int>(btn.label.size()), &r,
                      DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
    }

    if (!codeStatusText.empty()) {
        SelectObject(mem, fontSmall);
        SetTextColor(mem, codeCopied ? kColSuccess : kColFailure);
        RECT statusRc{18, 174, client.right - 18, 196};
        DrawTextW(mem, codeStatusText.c_str(),
                  static_cast<int>(codeStatusText.size()), &statusRc,
                  DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    }

    SelectObject(mem, oldFont);
    BitBlt(hdc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, oldBmp);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(hwnd, &ps);
}

LRESULT CALLBACK code_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case WM_MOUSEACTIVATE:
        return MA_NOACTIVATE;
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        paint_code_alert(hwnd);
        return 0;
    case WM_MOUSEMOVE: {
        POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
        TRACKMOUSEEVENT tme{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd, 0};
        TrackMouseEvent(&tme);
        int nextHover = -1;
        for (size_t i = 0; i < codeButtons.size(); ++i) {
            if (PtInRect(&codeButtons[i].rect, pt)) {
                nextHover = static_cast<int>(i);
                break;
            }
        }
        if (nextHover != codeHoverIndex) {
            codeHoverIndex = nextHover;
            InvalidateRect(hwnd, nullptr, FALSE);
        }
        return 0;
    }
    case WM_MOUSELEAVE:
        if (codeHoverIndex != -1) {
            codeHoverIndex = -1;
            InvalidateRect(hwnd, nullptr, FALSE);
        }
        return 0;
    case WM_LBUTTONUP: {
        POINT pt{static_cast<short>(LOWORD(lp)), static_cast<short>(HIWORD(lp))};
        for (const auto &btn : codeButtons) {
            if (PtInRect(&btn.rect, pt)) {
                if (btn.action == "close") {
                    hide_code_alert_ui(false, false);
                    present_code_alert_ui();
                } else if (btn.action == "copy") {
                    perform_code_copy();
                }
                break;
            }
        }
        return 0;
    }
    case WM_TIMER:
        if (wp == kTimerCodeExpiry) {
            hide_code_alert_ui(true, false);
            present_code_alert_ui();
        } else if (wp == kTimerClipboardExpiry) {
            clear_own_clipboard(codeHwnd);
            if (codeClipboardSeq == 0 && !IsWindowVisible(codeHwnd)) {
                KillTimer(codeHwnd, kTimerCodeGuard);
            }
        } else if (wp == kTimerCodeGuard) {
            long long now = epoch_now_ms();
            if (oris_win_blocked()) {
                hide_code_alert_ui(true, true);
            } else {
                if (codeClipboardSeq != 0 && codeClipboardExpiresAtMs > 0 &&
                    now >= codeClipboardExpiresAtMs) {
                    clear_own_clipboard(codeHwnd);
                }
                if (IsWindowVisible(codeHwnd) && !activeCode.code.empty() &&
                    now >= activeCode.expiresAtMs) {
                    hide_code_alert_ui(true, false);
                    present_code_alert_ui();
                } else if (!IsWindowVisible(codeHwnd) && codeClipboardSeq == 0) {
                    KillTimer(codeHwnd, kTimerCodeGuard);
                }
            }
        }
        return 0;
    case kMsgShowCodeAlert:
        present_code_alert_ui();
        return 0;
    case kMsgHideCodeAlert:
        hide_code_alert_ui(true, true);
        return 0;
    case kMsgRefreshLabels:
        if (IsWindowVisible(hwnd)) {
            InvalidateRect(hwnd, nullptr, TRUE);
        }
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

void overlay_ui_thread() {
    HINSTANCE instance = GetModuleHandleW(nullptr);
    fontRegular = CreateFontW(-15, 0, 0, 0, FW_MEDIUM, FALSE, FALSE, FALSE,
                              DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                              CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                              DEFAULT_PITCH | FF_SWISS, L"Microsoft YaHei UI");
    fontMedium = CreateFontW(-13, 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE,
                             DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                             CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                             DEFAULT_PITCH | FF_SWISS, L"Microsoft YaHei UI");
    fontSmall = CreateFontW(-12, 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
                            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                            DEFAULT_PITCH | FF_SWISS, L"Microsoft YaHei UI");
    fontCode = CreateFontW(-28, 0, 0, 0, FW_BOLD, FALSE, FALSE, FALSE,
                           DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                           CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
                           FIXED_PITCH | FF_MODERN, L"Consolas");

    // Explicit wide-char cursor ID (IDC_ARROW == 32512) compiles cleanly even
    // when UNICODE is not defined globally for third-party C++ headers.
    LPCWSTR arrowCursor = MAKEINTRESOURCEW(32512);

    WNDCLASSW capCls{};
    capCls.lpfnWndProc = caption_wnd_proc;
    capCls.hInstance = instance;
    capCls.hCursor = LoadCursorW(nullptr, arrowCursor);
    capCls.lpszClassName = L"OrisWinCaptionHudV1";
    RegisterClassW(&capCls);

    WNDCLASSW codeCls{};
    codeCls.lpfnWndProc = code_wnd_proc;
    codeCls.hInstance = instance;
    codeCls.hCursor = LoadCursorW(nullptr, arrowCursor);
    codeCls.lpszClassName = L"OrisWinCodeAlertV1";
    RegisterClassW(&codeCls);

    DWORD exStyle = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // DWM composites acrylic on a non-layered window. The owned GDI window
    // supplies the dark tint and fades independently, including on Windows 10.
    WNDCLASSW glassClass{};
    glassClass.lpfnWndProc = DefWindowProcW;
    glassClass.hInstance = instance;
    glassClass.lpszClassName = L"OrisCaptionBackdrop";
    glassClass.hbrBackground = static_cast<HBRUSH>(GetStockObject(BLACK_BRUSH));
    RegisterClassW(&glassClass);
    captionBackdrop = CreateWindowExW(exStyle | WS_EX_TRANSPARENT, glassClass.lpszClassName,
                                      L"", WS_POPUP, 0, 0, 0, 0, nullptr, nullptr, instance, nullptr);
    if (captionBackdrop) {
        constexpr DWORD systemBackdropType = 38, transientBackdrop = 3;
        const MARGINS glass{-1, -1, -1, -1};
        if (FAILED(DwmSetWindowAttribute(captionBackdrop, systemBackdropType, &transientBackdrop,
                                         sizeof(transientBackdrop))) ||
            FAILED(DwmExtendFrameIntoClientArea(captionBackdrop, &glass))) {
            DestroyWindow(captionBackdrop);
            captionBackdrop = nullptr;
        }
    }
    captionHwnd = CreateWindowExW(exStyle | WS_EX_LAYERED, capCls.lpszClassName,
                                  L"", WS_POPUP | WS_CLIPCHILDREN, 0, 0, 480,
                                  128, captionBackdrop, nullptr, instance, nullptr);
    LoadLibraryW(L"Msftedit.dll");
    INITCOMMONCONTROLSEX controls{sizeof(controls), ICC_DATE_CLASSES};
    InitCommonControlsEx(&controls);
    captionBody = CreateWindowExW(
        0, L"RICHEDIT50W", L"",
        WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE | ES_READONLY, 0, 0,
        0, 0, captionHwnd, nullptr, instance, nullptr);
    SendMessageW(captionBody, WM_SETFONT, reinterpret_cast<WPARAM>(fontRegular),
                 FALSE);
    SendMessageW(captionBody, EM_SETBKGNDCOLOR, 0, kColBg);
    captionChoices =
        CreateWindowExW(0, L"COMBOBOX", L"", WS_CHILD | CBS_DROPDOWNLIST, 0, 0,
                        0, 0, captionHwnd, nullptr, instance, nullptr);
    codeHwnd = CreateWindowExW(exStyle, codeCls.lpszClassName, L"", WS_POPUP,
                               0, 0, 384, 204, nullptr, nullptr, instance,
                               nullptr);

    {
        std::lock_guard<std::mutex> lock(uiReadyMutex);
        uiThreadReady = true;
    }
    uiReadyCv.notify_all();

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

void ensure_overlay_thread() {
    std::call_once(uiThreadOnce, [] { std::thread(overlay_ui_thread).detach(); });
    std::unique_lock<std::mutex> lock(uiReadyMutex);
    uiReadyCv.wait_for(lock, std::chrono::seconds(2), [] { return uiThreadReady; });
}

} // namespace

extern "C" int oris_win_caption_present(const char *id, const char *source,
                                        const char *text, int subtitleOnly,
                                        const char *notice, int isReminder,
                                        unsigned long long durationMs) {
    if (!id || !text || !*text)
        return 0;
    if (oris_win_blocked())
        return 0;
    ensure_overlay_thread();
    if (!captionHwnd || !captionBody || !captionChoices)
        return 0;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        pendingCaption = CaptionPayload{
            id,
            oris_utf16(source ? source : ""),
            oris_utf16(text),
            oris_utf16(notice ? notice : ""),
            subtitleOnly != 0,
            isReminder != 0,
            durationMs,
        };
    }
    PostMessageW(captionHwnd, kMsgShowCaption, 0, 0);
    return 1;
}

extern "C" void oris_caption_finished(const char *id) {
    if (!id || !captionHwnd)
        return;
    std::lock_guard<std::mutex> lock(stateMutex);
    finishedCaptionId = id;
    PostMessageW(captionHwnd, kMsgFinishCaption, 0, 0);
}

extern "C" void oris_win_caption_hide() {
    if (captionHwnd) {
        PostMessageW(captionHwnd, kMsgHideCaption, 0, 0);
    }
}

extern "C" void oris_win_caption_set_action_callback(CaptionActionCallback cb) {
    captionCallback.store(cb);
}

extern "C" int oris_win_code_alert_present(const char *id, const char *source,
                                           const char *subject, const char *code,
                                           long long expiresAtMs) {
    if (!id || !code || !*code)
        return 0;
    if (oris_win_blocked())
        return 0;
    ensure_overlay_thread();
    if (!codeHwnd)
        return 0;
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        for (auto it = pendingCodes.begin(); it != pendingCodes.end(); ++it) {
            if (it->id == id) {
                wipe_wstring(it->code);
                pendingCodes.erase(it);
                break;
            }
        }
        while (pendingCodes.size() >= 8) {
            wipe_wstring(pendingCodes.front().code);
            pendingCodes.pop_front();
        }
        pendingCodes.push_back(CodePayload{
            id,
            oris_utf16(source ? source : ""),
            oris_utf16(subject ? subject : ""),
            oris_utf16(code),
            expiresAtMs,
        });
    }
    PostMessageW(codeHwnd, kMsgShowCodeAlert, 0, 0);
    return 1;
}

extern "C" void oris_win_code_alert_hide() {
    if (codeHwnd) {
        PostMessageW(codeHwnd, kMsgHideCodeAlert, 0, 0);
    }
}

extern "C" void oris_win_code_alert_set_sms_allowed(int allowed) {
    smsCodesAllowed.store(allowed != 0);
}

extern "C" void oris_win_overlay_set_labels(
    const char *skip, const char *handled, const char *snooze,
    const char *closeTip, const char *copyBtn, const char *copiedStatus,
    const char *copyFailedStatus, const char *codeFromPrefix,
    const char *codeFromSuffix, const char *defaultSource,
    const char *defaultPurpose) {
    {
        std::lock_guard<std::mutex> lock(stateMutex);
        if (skip && *skip)
            sharedLabels.skip = oris_utf16(skip);
        if (handled && *handled)
            sharedLabels.handled = oris_utf16(handled);
        if (snooze && *snooze)
            sharedLabels.snooze = oris_utf16(snooze);
        if (closeTip && *closeTip)
            sharedLabels.closeTip = oris_utf16(closeTip);
        if (copyBtn && *copyBtn)
            sharedLabels.copyBtn = oris_utf16(copyBtn);
        if (copiedStatus && *copiedStatus)
            sharedLabels.copiedStatus = oris_utf16(copiedStatus);
        if (copyFailedStatus && *copyFailedStatus)
            sharedLabels.copyFailedStatus = oris_utf16(copyFailedStatus);
        if (codeFromPrefix)
            sharedLabels.codeFromPrefix = oris_utf16(codeFromPrefix);
        if (codeFromSuffix)
            sharedLabels.codeFromSuffix = oris_utf16(codeFromSuffix);
        if (defaultSource && *defaultSource)
            sharedLabels.defaultSource = oris_utf16(defaultSource);
        if (defaultPurpose && *defaultPurpose)
            sharedLabels.defaultPurpose = oris_utf16(defaultPurpose);
    }
    if (captionHwnd) {
        PostMessageW(captionHwnd, kMsgRefreshLabels, 0, 0);
    }
    if (codeHwnd) {
        PostMessageW(codeHwnd, kMsgRefreshLabels, 0, 0);
    }
}
