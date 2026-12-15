/* Spotiϝy for iFruit. SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include "player.h"

enum { PC_WIDTH = 864, PC_HEIGHT = 1536, ROWS = 6, GRID_COLS = 7 };
enum menu_style {
    IPHONE, IPHONE_DARK, LIQUID_GLASS, LIQUID_GLASS_DARK, GOLDEN_HOUR, VICE_PINK,
    GOLDEN_HOUR_DARK, VICE_PINK_DARK, MENU_STYLES
};
enum page { NOW_PLAYING, LIBRARY, SEARCH, QUEUE, SETTINGS, TABS, LETTERS, KEYBOARD };
enum section { ARTISTS, ALBUMS, GENRES, SONGS };
enum setting { STYLE, APP_ICON, LEVEL, SYNC, STOP, SETTINGS_COUNT };
enum { SETTING_TOP = 124, SETTING_STRIDE = 55, SETTING_HEIGHT = 49 };
enum { ICON_CHOICES = MENU_STYLES + 1, ICON_LEFT = 36, ICON_STRIDE = 40, ICON_TOP = 482 };
enum transport { SHUFFLE, PREV, TOGGLE, NEXT, REPEAT, BUTTONS };
enum command {
    UP, DOWN, LEFT, RIGHT, ACCEPT, BACK, ACTION, EXTRA, PREV_TAB, NEXT_TAB,
    PREV_PAGE, NEXT_PAGE, PAUSE_SONG, RELOAD, VOLUME_UP, VOLUME_DOWN,
    SKIP_BACK, SKIP_NEXT, TYPE_SPACE, ERASE, GO, CANCEL, PICK_STYLE
};

struct row {
    const char *title, *detail;
    unsigned duration;
    int playing;
};
struct screen {
    enum page page;
    enum menu_style style;
    int icon_choice; /* 0 follows the menu, 1..8 select a fixed style. */
    enum section section, kind;
    int cursor, pad, nested, moving, shuffle, repeat, volume, syncing, desktop;
    size_t total, first, queued;
    char letter;
    const char *heading, *message, *status, *query;
    struct row rows[ROWS];
    const uint8_t *cover;
    const struct px_track *track;
    const struct px_player_snapshot *playback;
};

static inline enum menu_style icon_style(const struct screen *u)
{
    return u->icon_choice ? (enum menu_style)(u->icon_choice-1) : u->style;
}

int view_init(void);
const uint8_t *view_draw(const struct screen *ui);
void view_destroy(void);
