/* Real app, renderer, decoder, WIC and HTTP. No device or game access. */
#include <windows.h>
#include <xinput.h>
#include "../quiet_pad.h"
#define quiet_pad(mode, held) ((void)&quiet_pad)
#define GetAsyncKeyState(key) ((void)(key), 0)
static WORD buttons;
static DWORD gamepad(DWORD slot, XINPUT_STATE *state)
{
    if (slot != 2) return ERROR_DEVICE_NOT_CONNECTED;
    *state = (XINPUT_STATE){.Gamepad = {.wButtons=buttons,.bRightTrigger=255,.bLeftTrigger=220}};
    return ERROR_SUCCESS;
}
#define XInputGetState gamepad
#include "../app.c"

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "Failed at line %d: %s (%s, %s)\n", __LINE__, #expr, library_message, playback.error); \
    exit(1); \
} } while (0)

static int windows_active, heard_music;
static size_t windows_frames;
static const uint8_t *frame;

/* Substitute the device only. Consume one real 10 ms stereo block per
 * active update, including while the phone is closed. */
int windows_audio(int enable)
{
    windows_active = enable;
    if (enable) {
        int16_t pcm[960];
        size_t n = px_player_pull(pcm, 480);
        CHECK(n <= 480);
        windows_frames += n;
        for (size_t i = 0; i < n * 2; ++i)
            if (pcm[i] > 1000 || pcm[i] < -1000) heard_music = 1;
    }
    return 0;
}

static void tick(int show)
{
    int result = plexify_update(show, show ? &frame : NULL);
    CHECK(result == 0 || (show && result == 2 && frame));
    CHECK(visible == show && playback.state != PX_PLAYER_ERROR);
    Sleep(windows_active ? 10 : 2);
}

#define WAIT_FOR(expr, show) do { \
    ULONGLONG deadline = GetTickCount64() + 6000; \
    while (!(expr) && GetTickCount64() < deadline) tick(show); \
    CHECK(expr); \
} while (0)

int main(void)
{
    tick(1);
    CHECK(online && !ui.desktop && !windows_active);
    WAIT_FOR(!ui.syncing, 1);
    CHECK(catalog.count == 2 && !strcmp(catalog.source, "Music"));
    CHECK(routed_axis("lefttrigger:a4",PAD_STICKS) && routed_axis("righttrigger:a5",PAD_STICKS));
    CHECK(routed_axis("leftx:a0",PAD_STICKS) && routed_axis("righty:a3",PAD_STICKS));
    CHECK(!routed_axis("a:b1",PAD_STICKS) && !routed_axis("dpup:h0.1",PAD_STICKS));
    buttons = XINPUT_GAMEPAD_X;
    tick(1);
    CHECK(page == LIBRARY);
    buttons = 0;
    tick(1);
    CHECK(!navigate(LEFT) && view_kind == SONGS);
    tick(1);
    CHECK(ui.total == 2 && !strcmp(ui.rows[0].title, "A song"));
    CHECK(!navigate(ACCEPT) && page == NOW_PLAYING);
    WAIT_FOR(playback.state == PX_PLAYER_PLAYING && ui.cover && heard_music && playback.elapsed_ms, 1);
    CHECK(!strcmp(current.key, "11") && windows_active && windows_frames);
    CHECK(!memcmp(ui.cover, "\x80\x40\x20\xff", 4));
    CHECK(!memcmp(frame + 4 * (490 * PC_WIDTH + 432), ui.cover, 3));
    uint64_t first = playback.request_seq;
    CHECK(!navigate(PAUSE_SONG));
    tick(1);
    CHECK(playback.paused && !windows_active);
    size_t parked = windows_frames;
    for (int i = 0; i < 10; ++i) tick(0);
    CHECK(!visible && !windows_active && windows_frames == parked);
    CHECK(playback.paused && playback.elapsed_ms == parked * 1000 / 48000);
    tick(1);
    CHECK(!navigate(PAUSE_SONG));
    tick(1);
    CHECK(!playback.paused && windows_active && windows_frames == parked + 480);
    heard_music = 0;
    for (int i = 0; i < 15; ++i) tick(0);
    CHECK(!visible && windows_active && heard_music && windows_frames == parked + 16 * 480);
    CHECK(playback.request_seq == first && playback.elapsed_ms > parked * 1000 / 48000);
    WAIT_FOR(!strcmp(current.key, "12") && playback.state == PX_PLAYER_PLAYING && ui.cover, 0);
    CHECK(!visible && windows_active && playback.request_seq != first && playback.finished_seq == first);
    heard_music = 0;
    WAIT_FOR(heard_music && playback.elapsed_ms, 0);
    CHECK(sequence_position == 1 && history_count == 1 && !strcmp(history[0].text, "11"));
    CHECK(!memcmp(ui.cover, "\x40\x20\x80\xff", 4));
    tick(1);
    CHECK(!memcmp(frame + 4 * (490 * PC_WIDTH + 432), ui.cover, 3));
    plexify_shutdown();
    CHECK(!windows_active);
    puts("Passed Plex sync, library selection, covers, Windows playback, pause, resume and hidden auto-next");
    return 0;
}
