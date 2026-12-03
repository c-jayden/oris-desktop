// Exercise the production GDI drawing path without a visible desktop or real messages.
#include "../../src-tauri/native/WindowsOverlay.cpp"
#include <cassert>

extern "C" int oris_win_blocked() { return 0; }

int main() {
    HDC dc = CreateCompatibleDC(nullptr);
    BITMAPINFO info{};
    info.bmiHeader = {sizeof(BITMAPINFOHEADER), 480, -128, 1, 32, BI_RGB};
    void *pixels = nullptr;
    HBITMAP bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &pixels, nullptr, 0);
    assert(dc && bitmap);
    HGDIOBJ original = SelectObject(dc, bitmap);

    captionButtons.push_back({{440, 8, 468, 36}, "close", L"", false});
    for (unsigned remaining : {0u, 2500u}) {
        captionRemainingMs = remaining;
        draw_caption(dc, RECT{0, 0, 480, 128});
        assert(GetPixel(dc, 0, 64) == kColBg); // No dark outline.
        assert(GetPixel(dc, 454, 22) == RGB(255, 255, 255));
        assert(GetPixel(dc, 454, 16) == RGB(64, 63, 71)); // Permanent close disk.
    }
    SelectObject(dc, original);
    DeleteObject(bitmap);
    DeleteDC(dc);
}
