/* Standalone Windows player, adapted from Digamma-PC. SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0a00
#endif
#ifndef UNICODE
#define UNICODE
#endif
#include "ui.h"
#include <windows.h>
#include <windowsx.h>
#include <mmsystem.h>
#include <string.h>

__declspec(dllimport) int plexify_update(int visible, const uint8_t **pixels);
__declspec(dllimport) void plexify_shutdown(void);
__declspec(dllimport) void plexify_desktop(void);
__declspec(dllimport) void plexify_pointer(int x, int y, int action);

/* The DLL owns its frame only until the next poll. Retain a full-resolution
 * copy for repaints while paused and for rescaling during window drags. */
static uint8_t pixels[PC_WIDTH * PC_HEIGHT * 4];
static int ready;

/* Drawing and hit testing share the exact same rounded destination rectangle. */
static RECT viewport(RECT client)
{
    int w = client.right, h = client.bottom;
    if (w * PC_HEIGHT > h * PC_WIDTH) w = MulDiv(h, PC_WIDTH, PC_HEIGHT);
    else h = MulDiv(w, PC_HEIGHT, PC_WIDTH);
    int x = (client.right - w) / 2, y = (client.bottom - h) / 2;
    return (RECT){x, y, x + w, y + h};
}

static void pointer_event(HWND window, UINT message, WPARAM key, LPARAM data)
{
    POINT p = {GET_X_LPARAM(data), GET_Y_LPARAM(data)};
    RECT client;
    if (!ready || !GetClientRect(window, &client)) return;
    if (message == WM_MOUSEWHEEL && !ScreenToClient(window, &p)) return;
    RECT area = viewport(client);
    if (!PtInRect(&area, p)) return;
    int x = (p.x - area.left) * (PC_WIDTH / 2) / (area.right - area.left);
    int y = (p.y - area.top) * (PC_HEIGHT / 2) / (area.bottom - area.top);
    if (message == WM_MOUSEWHEEL) {
        /* Precision wheels may send several partial deltas per notch. */
        static int wheel;
        wheel += GET_WHEEL_DELTA_WPARAM(key);
        while (wheel >= WHEEL_DELTA || wheel <= -WHEEL_DELTA) {
            int up = wheel > 0;
            wheel += up ? -WHEEL_DELTA : WHEEL_DELTA;
            plexify_pointer(x, y, up ? 2 : 3);
        }
    } else {
        plexify_pointer(x, y, message == WM_RBUTTONDOWN ? 1 : 0);
    }
}

static void paint(HWND window)
{
    static const BITMAPINFO bitmap = {
        .bmiHeader = {
            .biSize = sizeof(BITMAPINFOHEADER), .biWidth = PC_WIDTH,
            .biHeight = -PC_HEIGHT, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB
        }
    };
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(window, &ps);
    RECT client;
    GetClientRect(window, &client);
    RECT area = viewport(client);
    int w = area.right - area.left, h = area.bottom - area.top;
    if (ready && w > 0 && h > 0) {
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, NULL);
        StretchDIBits(dc, area.left, area.top, w, h, 0, 0, PC_WIDTH, PC_HEIGHT,
                      pixels, &bitmap, DIB_RGB_COLORS, SRCCOPY);
        ExcludeClipRect(dc, area.left, area.top, area.right, area.bottom);
    }
    FillRect(dc, &client, GetStockObject(BLACK_BRUSH));
    EndPaint(window, &ps);
}

static LRESULT CALLBACK desktop_proc(HWND window, UINT message, WPARAM key, LPARAM data)
{
    switch (message) {
    case WM_PAINT:
        paint(window);
        return 0;
    case WM_LBUTTONDOWN:
    case WM_RBUTTONDOWN:
    case WM_MOUSEWHEEL:
        pointer_event(window, message, key, data);
        return 0;
    case WM_RBUTTONUP:
        return 0;
    case WM_CHAR:
        /* The player polls keyboard and XInput state on the UI thread. */
        return 0;
    case WM_ERASEBKGND:
        return 1;
    case WM_DPICHANGED: {
        const RECT *r = (const RECT *)data;
        SetWindowPos(window, NULL, r->left, r->top, r->right - r->left, r->bottom - r->top,
                     SWP_NOZORDER | SWP_NOACTIVATE);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, key, data);
}

static HWND create_window(HINSTANCE instance)
{
    WNDCLASSW wc = {
        .style = CS_HREDRAW | CS_VREDRAW, .lpfnWndProc = desktop_proc,
        .hInstance = instance, .lpszClassName = L"SpotifyIfruitDesktop",
        .hIcon = LoadIconW(instance, MAKEINTRESOURCEW(1)), .hCursor = LoadCursorW(NULL, IDC_ARROW)
    };
    if (!RegisterClassW(&wc)) return NULL;
    POINT cursor = {0};
    GetCursorPos(&cursor);
    MONITORINFO monitor = {.cbSize = sizeof monitor};
    if (!GetMonitorInfoW(MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST), &monitor)) return NULL;
    RECT area = monitor.rcWork;
    int width = area.right - area.left, height = area.bottom - area.top;
    DWORD style = WS_OVERLAPPEDWINDOW;
    HWND window = CreateWindowW(wc.lpszClassName, L"Spotiϝy", style, area.left, area.top,
                                100, 100, NULL, NULL, instance, NULL);
    if (!window) return NULL;

    /* Measure the frame on the chosen monitor before showing the window. */
    RECT border = {0};
    AdjustWindowRectExForDpi(&border, style, FALSE, 0, GetDpiForWindow(window));
    int dx = border.right - border.left, dy = border.bottom - border.top;
    int unit = min((width * 9 / 10 - dx) / 9, (height * 9 / 10 - dy) / 16);
    int w = 9 * unit + dx, h = 16 * unit + dy;
    SetWindowPos(window, NULL, area.left + (width - w) / 2, area.top + (height - h) / 2,
                 w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    return window;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE previous, LPSTR command, int show)
{
    (void)previous;
    (void)command;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HWND window = create_window(instance);
    if (!window) return 1;
    plexify_desktop();
    ShowWindow(window, show);

    int active = 0;
    ULONGLONG next_tick = 0;
    for (;;) {
        MSG message;
        while (PeekMessageW(&message, NULL, 0, 0, PM_REMOVE)) {
            if (message.message == WM_QUIT) goto done;
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        int focused = GetForegroundWindow() == window && !IsIconic(window) && IsWindowVisible(window);
        if (focused != active) {
            active = focused;
            if (active) timeBeginPeriod(1);
            else {
                timeEndPeriod(1);
                next_tick = 0;
            }
        }
        DWORD delay = 8;
        if (active) {
            const uint8_t *frame = NULL;
            int result = plexify_update(1, &frame);
            if (result < 0) {
                DestroyWindow(window);
                break;
            }
            if (result > 0 && frame) {
                memcpy(pixels, frame, sizeof pixels);
                ready = 1;
                InvalidateRect(window, NULL, FALSE);
                UpdateWindow(window);
            }
        } else {
            /* Keep the playback queue moving without reading controls intended
             * for other windows. An early wake for paint or resize must not
             * restart the interval or cause excessive background polling. */
            ULONGLONG now = GetTickCount64();
            if (now >= next_tick) {
                plexify_update(0, NULL);
                next_tick = now + 100;
            }
            delay = (DWORD)(next_tick - now);
        }
        MsgWaitForMultipleObjectsEx(0, NULL, delay, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
done:
    if (active) timeEndPeriod(1);
    plexify_shutdown();
    return 0;
}
