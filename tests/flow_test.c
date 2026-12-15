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

static void check_style_frames(void)
{
    buttons = XINPUT_GAMEPAD_Y;
    tick(1);
    CHECK(page == SETTINGS && selected[SETTINGS] == STYLE && ui.style == VICE_PINK_DARK);
    for (int style = 0; style < MENU_STYLES; ++style) {
        buttons = 0;
        tick(1);
        buttons = XINPUT_GAMEPAD_DPAD_RIGHT;
        frame = NULL;
        CHECK(plexify_update_v2(1, &frame) == 4 && frame);
        CHECK((int)ui.style == style);
        /* The host can read the new selection immediately. */
        ui.style = (style + 1) % MENU_STYLES;
        preferences();
        CHECK((int)ui.style == style);
        buttons = 0;
        int idle = plexify_update_v2(1, &frame);
        CHECK(idle == 0 || idle == 2);
    }
    buttons = XINPUT_GAMEPAD_DPAD_LEFT;
    CHECK(plexify_update(1, &frame) == 2 && ui.style == GOLDEN_HOUR_DARK);
    buttons = 0;
    tick(1);
    buttons = XINPUT_GAMEPAD_A;
    CHECK(plexify_update(1, &frame) == 2 && ui.style == VICE_PINK_DARK);
    buttons = 0;
    tick(1);
    buttons = XINPUT_GAMEPAD_DPAD_DOWN;
    tick(1);
    CHECK(selected[SETTINGS] == APP_ICON && !ui.icon_choice);
    for (int i=1; i<=ICON_CHOICES; ++i) {
        buttons = 0;
        tick(1);
        buttons = XINPUT_GAMEPAD_DPAD_RIGHT;
        CHECK(plexify_update_v2(1, &frame) == 4 && frame);
        int choice = i % ICON_CHOICES;
        CHECK(ui.icon_choice == choice && ui.style == VICE_PINK_DARK);
        ui.icon_choice = -1;
        preferences();
        CHECK(ui.icon_choice == choice);
        CHECK((int)icon_style(&ui) == (choice ? choice-1 : VICE_PINK_DARK));
    }
    buttons = 0;
    tick(1);
    buttons = XINPUT_GAMEPAD_B;
    CHECK(plexify_update_v2(1, &frame) == 2 && page == NOW_PLAYING);
    buttons = 0;
    tick(1);
}

int main(void)
{
    tick(1);
    CHECK(online && !ui.desktop && !windows_active);
    plexify_video_focus(1);
    plexify_video_focus(0);
    CHECK(!windows_active && playback.state == PX_PLAYER_STOPPED);
    WAIT_FOR(!ui.syncing, 1);
    CHECK(catalog.count == 2 && !strcmp(catalog.source, "Music"));
    check_style_frames();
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
    plexify_video_focus(1);
    for (int i = 0; i < 10; ++i) tick(0);
    plexify_video_focus(0);
    tick(0);
    CHECK(!visible && !windows_active && windows_frames == parked);
    CHECK(playback.paused && playback.elapsed_ms == parked * 1000 / 48000);
    tick(1);
    CHECK(!navigate(PAUSE_SONG));
    tick(1);
    CHECK(!playback.paused && windows_active && windows_frames == parked + 480);
    int volume = playback.volume;
    plexify_video_focus(1);
    CHECK(!windows_active && playback.paused);
    plexify_video_focus(1);
    for (int i = 0; i < 10; ++i) tick(0);
    CHECK(!windows_active && playback.paused && windows_frames == parked + 480);
    plexify_video_focus(0);
    plexify_video_focus(0);
    CHECK(!playback.paused && playback.volume == volume && ui.volume == volume);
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
    plexify_video_focus(1);
    stop_music();
    plexify_video_focus(0);
    tick(0);
    CHECK(!windows_active && playback.state == PX_PLAYER_STOPPED);
    plexify_shutdown();
    CHECK(!windows_active);
    puts("Passed Plex sync, library selection, covers, Windows playback, video focus, pause, resume and hidden auto-next");
    return 0;
}
