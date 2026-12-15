/* Native-resolution Windows phone UI. SPDX-License-Identifier: GPL-3.0-or-later */
#include "ui.h"
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>

static HDC dc;
static HBITMAP bitmap, old_bitmap;
static uint8_t *pixels;
#include "surfaces.h"
#include "build/header_icon.h"

enum { TITLE, COMPACT, BODY, SMALL, MONO, BRAND, NUMBER, GLYPH, BIG_ICON, MICRO, FONTS };
static HFONT fonts[2][FONTS];
static HFONT *face;
static enum menu_style style;
struct palette {
    COLORREF background, panel, line, faint, text, secondary, accent, focus, on_focus, key, warning;
};
static const struct palette palettes[] = {
    [IPHONE] = {
        INK(0xf2f2f7), INK(0xffffff), INK(0xdcdce1), INK(0x93939e), INK(0x121216),
        INK(0x5e5e69), INK(0x0065db), INK(0x0074ed), INK(0xffffff), INK(0xe1e3ed), INK(0x9e4300)
    },
    [IPHONE_DARK] = {
        INK(0x000000), INK(0x1c1c1e), INK(0x38383a), INK(0x919198), INK(0xfafafa),
        INK(0xbdbdc5), INK(0x64b5ff), INK(0x006de0), INK(0xffffff), INK(0x202d40), INK(0xffb34d)
    },
    [LIQUID_GLASS] = {
        INK(0x0a2045), INK(0x173765), INK(0x53779c), INK(0xb1d5f7), INK(0xffffff),
        INK(0xd9edff), INK(0xacfcff), INK(0xe0f6ff), INK(0x082554), INK(0x234976), INK(0xffdd92)
    },
    [LIQUID_GLASS_DARK] = {
        INK(0x070916), INK(0x191c39), INK(0x474d72), INK(0xb4b7db), INK(0xf9faff),
        INK(0xd3d8f8), INK(0xc9c0ff), INK(0xe3ddff), INK(0x191636), INK(0x2d2d53), INK(0xffbda3)
    },
    [GOLDEN_HOUR] = {
        INK(0xfff2e8), INK(0xfff6ee), INK(0xe2bdc4), INK(0x966381), INK(0x331839),
        INK(0x673759), INK(0x813055), INK(0x632967), INK(0xfffaf5), INK(0xffdbca), INK(0x9f322c)
    },
    [VICE_PINK] = {
        INK(0x310f42), INK(0x44154f), INK(0x86517d), INK(0xf4b1d6), INK(0xfff6fd),
        INK(0xffcee4), INK(0xffafd3), INK(0xffd9e7), INK(0x450e46), INK(0x682055), INK(0xffcb83)
    },
    [GOLDEN_HOUR_DARK] = {
        INK(0x0a0d1e), INK(0x17192e), INK(0x494362), INK(0xd2a995), INK(0xfff6eb),
        INK(0xe6cfcb), INK(0xffca80), INK(0xffbf72), INK(0x281526), INK(0x39293a), INK(0xffae87)
    },
    [VICE_PINK_DARK] = {
        INK(0x0e0614), INK(0x1c0d23), INK(0x593453), INK(0xe88cb8), INK(0xfff2fa),
        INK(0xeac4db), INK(0xff83bd), INK(0xff75ae), INK(0x280a20), INK(0x40172f), INK(0xffbe89)
    },
};

static int is_glass(enum menu_style s)
{
    return s == LIQUID_GLASS || s == LIQUID_GLASS_DARK;
}

static const struct palette *look;
#include "coast.h"
void view_destroy(void)
{
    if (old_bitmap) SelectObject(dc, old_bitmap);
    if (bitmap) DeleteObject(bitmap);
    if (dc) DeleteDC(dc);
    destroy_glass();
    destroy_coast();
    for (int s = 0; s < 2; ++s) for (int i = 0; i < FONTS; ++i) {
        if (fonts[s][i]) DeleteObject(fonts[s][i]);
        fonts[s][i] = NULL;
    }
    dc = NULL;
    old_bitmap = bitmap = NULL;
    pixels = NULL;
}

int view_init(void)
{
    BITMAPINFO info = {.bmiHeader = {
        .biSize = sizeof(BITMAPINFOHEADER), .biWidth = PC_WIDTH, .biHeight = -PC_HEIGHT,
        .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB
    }};
    dc = CreateCompatibleDC(NULL);
    bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, (void **)&pixels, NULL, 0);
    if (!dc || !bitmap) goto fail;
    old_bitmap = SelectObject(dc, bitmap);
    SetBkMode(dc, TRANSPARENT);
    SelectObject(dc, GetStockObject(NULL_PEN));
    SelectObject(dc, GetStockObject(DC_BRUSH));
    static const int sizes[2][FONTS] = {
        {40,30,20,17,15,18,19,23,32,13}, {41,30,20,17,15,18,19,23,32,13}
    };
    for (int s = 0; s < 2; ++s) for (int i = 0; i < FONTS; ++i) {
        int weight = i == TITLE || i == COMPACT ? FW_BOLD :
                     i == BODY || i == NUMBER ? FW_NORMAL : FW_SEMIBOLD;
        fonts[s][i] = CreateFontW(-2 * sizes[s][i], 0, 0, 0, weight,
                               0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                               ANTIALIASED_QUALITY, DEFAULT_PITCH, (i == GLYPH || i == BIG_ICON) ? L"Segoe MDL2 Assets" : L"Segoe UI");
        if (!fonts[s][i]) goto fail;
    }
    return 1;
fail:
    view_destroy();
    return 0;
}

/* Layout uses half-size units. GDI rasterizes at the final 864 x 1536. */
static void box(int x, int y, int w, int h, int radius, COLORREF color)
{
    SetDCBrushColor(dc, color);
    if (radius) RoundRect(dc, 2*x, 2*y, 2*(x+w)+1, 2*(y+h)+1, 4*radius, 4*radius);
    else Rectangle(dc, 2*x, 2*y, 2*(x+w)+1, 2*(y+h)+1);
}

static const char *style_names[MENU_STYLES] = {
    "iPhone","iPhone Dark","Liquid Glass","Liquid Glass Dark","Golden Hour","Vice Pink",
    "Golden Hour Dark","Vice Pink Dark"
};



/* Spotiϝy uses the same native surfaces, palette values and screen geometry
 * as Digamma-PC. Text from Plex is UTF-8, including music in non-Latin scripts. */
static void label(int x,int y,int w,int h,int font,COLORREF color,const char *s,UINT align)
{
    wchar_t text[768];
    if (!s || !MultiByteToWideChar(CP_UTF8,0,s,-1,text,ARRAYSIZE(text))) return;
    RECT r = {2*x,2*y,2*(x+w),2*(y+h)};
    SelectObject(dc,face[font]);
    SetTextColor(dc,color);
    DrawTextW(dc,text,-1,&r,align|DT_NOPREFIX|
              (align & DT_WORDBREAK ? 0 : DT_SINGLELINE|DT_VCENTER|DT_END_ELLIPSIS));
}

static void icon(int x,int y,wchar_t code,COLORREF ink,int big)
{
    RECT r = {2*x-52,2*y-52,2*x+52,2*y+52};
    SelectObject(dc,face[big ? BIG_ICON : GLYPH]);
    SetTextColor(dc,ink);
    DrawTextW(dc,&code,1,&r,DT_SINGLELINE|DT_CENTER|DT_VCENTER);
}

static void panel(int x,int y,int w,int h,int r,int focus)
{
    if (is_glass(style)) lens(x,y,w,h,r,focus);
    else if (is_coast(style)) coast_panel(x,y,w,h,r,focus);
    else round_box(x,y,w,h,r,focus ? look->focus : look->panel);
}

static void waveform(int x,int y,COLORREF ink)
{
    static const int height[] = {8,16,25,12,19,8};
    for (int i=0;i<6;++i) round_box(x+i*5,y-height[i]/2,3,height[i],1,ink);
}

static void brand_icon(enum menu_style effective_style, int left, int top)
{
    GdiFlush();
    for (int y=0; y<HEADER_SIZE; ++y) {
        uint32_t *row = (uint32_t *)pixels + (2*top+y)*PC_WIDTH + 2*left;
        for (int x=0; x<HEADER_SIZE; ++x) {
            uint32_t src = header_icon[effective_style][y][x];
            row[x] = mix(row[x],src,src>>24,255);
        }
    }
}

static void heading(const struct screen *u)
{
    COLORREF brand = is_coast(style) ? INK(0xfff0db) : look->accent;
    brand_icon(icon_style(u),20,18);
    label(64,19,180,32,BRAND,brand,"Spotiϝy",DT_LEFT);
    panel(275,18,136,36,18,0);
    icon(296,36,0xe7f5,look->accent,0);
    label(312,18,88,36,MONO,look->text,"Windows",DT_CENTER);
    label(22,51,389,57,TITLE,is_coast(style) ? INK(0xffffff) : look->text,u->heading,DT_LEFT);
}

static void footer(const struct screen *u)
{
    static const wchar_t symbol[] = {0xe8d6,0xe8f1,0xe721,0xe90b,0xe713};
    static const char *const names[] = {"Playing","Library","Search","Queue","Settings"};
    int active = u->page == KEYBOARD ? SEARCH : u->page == LETTERS ? LIBRARY : u->page;
    panel(14,679,404,75,27,0);
    for (int i=0;i<TABS;++i) {
        int x = 60+i*78;
        COLORREF ink = i == active ? look->on_focus : look->secondary;
        if (i == active) round_box(x-37,686,74,61,22,look->focus);
        icon(x,705,symbol[i],ink,0);
        label(x-37,720,74,22,MICRO,ink,names[i],DT_CENTER);
        if (i == QUEUE && u->queued) round_box(x+16,694,7,7,3,ink);
    }
}

static void hint(const struct screen *u,const char *keys)
{
    panel(16,610,400,57,18,0);
    label(24,613,384,25,MONO,look->text,keys,DT_CENTER);
    label(22,637,388,24,MICRO,look->secondary,u->pad ?
          "LB / RB   Switch tab       B   Back       Menu   Play / pause" :
          "Tab   Switch tab       Backspace   Back       Space   Play / pause",DT_CENTER);
}

static void duration(char *text,unsigned ms)
{
    snprintf(text,24,"%u:%02u",ms/60000,(ms/1000)%60);
}

static void list_view(const struct screen *u)
{
    if (u->page == LIBRARY) {
        static const char *const sections[] = {"Artists","Albums","Genres","Songs"};
        panel(17,114,398,48,20,0);
        for (int i=0;i<4;++i) {
            int active = i == (int)u->section, x = 23+97*i;
            if (active) round_box(x,120,95,36,15,look->focus);
            label(x,120,95,36,SMALL,active ? look->on_focus : look->secondary,sections[i],DT_CENTER);
        }
    } else {
        panel(17,114,398,48,20,0);
        icon(45,138,u->page == QUEUE ? 0xe90b : 0xe721,look->accent,0);
        const char *s = u->page == QUEUE ? (u->moving ? "Move track with ↑ ↓" : "Your queue") :
                        u->query[0] ? u->query : "Find songs, albums or artists";
        label(71,114,322,48,BRAND,look->text,s,DT_LEFT);
    }
    if (!u->total) {
        panel(17,220,398,245,26,0);
        icon(216,270,u->page == QUEUE ? 0xe710 : u->page == SEARCH ? 0xe721 : 0xe8d6,look->accent,1);
        const char *empty = u->page == QUEUE ? "Your queue is empty" :
                            u->page == SEARCH && !u->query[0] ? "Start a search" :
                            u->syncing ? "Syncing…" : "No matches";
        label(27,304,378,43,COMPACT,look->text,empty,DT_CENTER);
        const char *action = u->page == QUEUE ? "Press X on a song to add it here." :
            u->page == SEARCH ? (u->pad ? "Press A to open the keyboard." : "Press Enter to type a search.") : u->message;
        label(40,362,352,91,SMALL,look->secondary,action,DT_CENTER|DT_WORDBREAK);
    } else {
        size_t count = min(ROWS,u->total-u->first);
        for (size_t i=0;i<count;++i) {
            const struct row *row = u->rows+i;
            int y = 174+(int)i*64;
            int active = (size_t)u->cursor == i+u->first;
            if (is_glass(style) || is_coast(style)) panel(17,y,398,59,18,active);
            else {
                COLORREF color = active ? look->focus : look->panel;
                surface(17,y,398,64,i ? 0 : 18,i+1 == count ? 18 : 0,color,color);
                if (i && !active && (size_t)(u->cursor+1) != i+u->first)
                    box(75,y,338,1,0,look->line);
            }
            COLORREF ink = active ? look->on_focus : look->text;
            COLORREF sub = active ? ink : look->secondary;
            static const wchar_t symbols[] = {0xe77b,0xe958,0xe8ec,0xe8d6};
            if (row->playing) waveform(35,y+31,active ? ink : look->accent);
            else if (u->page==QUEUE) {
                char index[24];
                snprintf(index,sizeof index,"%zu",u->first+i+1);
                label(24,y+1,48,58,BRAND,active ? ink : look->accent,index,DT_CENTER);
            } else icon(49,y+31,symbols[u->kind],active ? ink : look->accent,0);
            label(77,y+5,249,28,BODY,ink,row->title,DT_LEFT);
            label(77,y+32,250,23,MONO,sub,row->detail,DT_LEFT);
            if (u->moving && active) icon(374,y+31,0xe8cb,ink,0);
            else if (row->duration) {
                char time[24]; duration(time,row->duration);
                label(329,y+7,64,46,MONO,sub,time,DT_RIGHT);
            } else if (u->kind != SONGS) icon(383,y+31,0xe76c,sub,0);
        }
        panel(17,565,398,36,16,0);
        char numbers[72];
        snprintf(numbers,sizeof numbers,"%d / %zu",u->cursor+1,u->total);
        char filter[32];
        snprintf(filter,sizeof filter,"Starts with %c",u->letter ? u->letter : ' ');
        label(31,565,243,36,MONO,look->secondary,u->page == LIBRARY && u->letter ? filter : u->message,DT_LEFT);
        label(275,565,124,36,MONO,look->accent,numbers,DT_RIGHT);
    }
    const char *action = u->page == QUEUE ? (u->moving ? "↑ ↓   Move       A / Enter   Done" :
        "X   Remove         Y   Move         ↑ ↓   Select") : u->page == SEARCH ?
        "Y   Search        X   Queue        ↑ ↓   Select" : u->kind == SONGS ?
        "← →   Section       X   Queue       Y   A–Z" :
        (u->pad ? "← →   Section       A   Open       Y   A–Z" : "← →   Section       Enter   Open       Y   A–Z");
    hint(u,action);
}

static void settings_view(const struct screen *u)
{
    static const char *const names[] = {"Menu style","App icon","Volume","Sync library","Stop playback"};
    static const wchar_t symbols[] = {0xe790,0xe8b9,0xe995,0xe72c,0xe71a};
    char percent[20];
    snprintf(percent,sizeof percent,"%d%%",u->volume);
    const char *values[] = {style_names[style],u->icon_choice ? style_names[icon_style(u)] : "Match theme",percent,
                            u->syncing ? "Syncing…" : "Refresh",u->track->key[0] ? "Stop" : "Idle"};
    for (int i=0;i<SETTINGS_COUNT;++i) {
        int active = u->cursor == i, y = SETTING_TOP + SETTING_STRIDE*i;
        panel(17,y,398,SETTING_HEIGHT,18,active);
        COLORREF ink = active ? look->on_focus : look->text;
        icon(46,y+SETTING_HEIGHT/2,symbols[i],active ? ink : look->accent,0);
        label(71,y,146,SETTING_HEIGHT,BRAND,ink,names[i],DT_LEFT);
        label(218,y,173,SETTING_HEIGHT,SMALL,active ? ink : look->accent,values[i],DT_RIGHT);
    }
    panel(17,406,398,190,23,0);
    if (u->cursor == STYLE) {
        label(36,417,305,35,BODY,look->text,style_names[style],DT_LEFT);
        char count[14];
        snprintf(count,sizeof count,"%u / 8",(unsigned)style+1);
        label(322,417,70,35,SMALL,look->accent,count,DT_RIGHT);
        for (int i=0;i<MENU_STYLES;++i) {
            const struct palette *p = palettes+i;
            int x = 33+46*i;
            COLORREF top = p->background, bottom = top;
            if (is_coast(i)) { top = INK(shores[i].sky[0]); bottom = INK(shores[i].sky[3]); }
            if (is_glass(i)) top = i == LIQUID_GLASS ? INK(0x219bcb) : INK(0x5353b9);
            round_box(x-2,466,42,72,11,i == (int)style ? look->accent : look->line);
            surface(x+1,469,36,66,8,8,top,bottom);
            round_box(x+6,477,18,3,1,is_coast(i) ? INK(0xffffff) : p->text);
            round_box(x+5,486,28,12,4,p->focus);
            round_box(x+5,501,28,12,4,p->panel);
            round_box(x+11,519,16,9,4,p->accent);
        }
        label(30,549,372,36,MONO,look->secondary,"Use ← or → to preview. Changes save automatically.",DT_CENTER);
    } else if (u->cursor == APP_ICON) {
        label(36,417,305,35,BODY,look->text,values[APP_ICON],DT_LEFT);
        char count[14];
        snprintf(count,sizeof count,"%d / %d",u->icon_choice+1,ICON_CHOICES);
        label(322,417,70,35,SMALL,look->accent,count,DT_RIGHT);
        for (int i=0;i<ICON_CHOICES;++i) {
            int x = ICON_LEFT + ICON_STRIDE*i;
            int active = i == u->icon_choice;
            if (active) round_box(x,ICON_TOP,40,40,20,look->accent);
            if (i) brand_icon((enum menu_style)(i-1),x+2,ICON_TOP+2);
            else {
                round_box(x+2,ICON_TOP+2,36,36,18,look->panel);
                icon(x+20,ICON_TOP+20,0xe71b,look->accent,0);
            }
        }
        label(30,549,372,36,MONO,look->secondary,u->icon_choice ?
              "Keep this icon when the menu style changes." : "The icon follows your menu style.",DT_CENTER);
    } else {
        const char *info = u->cursor == LEVEL ? "Adjust Spotiϝy volume with ← or →. Music plays through your default Windows audio device." :
            u->cursor == STOP ? "Stop the music and keep your queue for next time." : u->message;
        label(36,423,359,39,BODY,look->accent,names[u->cursor],DT_LEFT);
        label(36,469,358,115,BRAND,look->text,info,DT_WORDBREAK);
    }
    hint(u,u->pad ? "↑ ↓   Select       ← →   Change       A   Apply" : "↑ ↓   Select       ← →   Change       Enter   Apply");
}

static void keyboard_view(const struct screen *u)
{
    int letters = u->page == LETTERS;
    panel(18,121,396,64,21,0);
    label(36,121,360,64,BODY,look->text,letters ? "Filter the current list by initial" :
          *u->query ? u->query : "Type to search…",DT_LEFT);
    for (int i=0;i<(letters ? 28 : 42);++i) {
        int x = 18+i%7*57, y = 207+i/7*63;
        char key[2] = {(char)(i<26 ? 'A'+i : '0'+i-26),0};
        static const char *const labels[] = {"Space",".","–","Del","Clear","Go"};
        const char *text = letters && i>=26 ? (i==26 ? "All" : "Back") : i>=36 ? labels[i-36] : key;
        panel(x,y,53,56,16,u->cursor==i);
        label(x,y,53,56,strlen(text)>1 ? MONO : BODY,u->cursor==i ? look->on_focus : look->text,text,DT_CENTER);
    }
    panel(18,610,396,57,18,0);
    label(23,610,386,57,MONO,look->secondary,letters ? "Choose a letter or All to clear the filter" :
          u->pad ? "A   Type       X   Delete       Y   Search       B   Back" :
          "Type directly       Enter   Search       Esc   Close",DT_CENTER);
}

/* A theme-matched vinyl sleeve for tracks without a cover. */
static void vinyl(int x,int y)
{
    COLORREF top = look->focus, bottom = look->accent;
    if (style == IPHONE || style == IPHONE_DARK) { top = INK(0x61d8ff); bottom = INK(0x5441c6); }
    else if (is_coast(style)) { top = INK(shores[style].sky[1]); bottom = INK(shores[style].sky[4]); }
    else { top = INK(0x6ce6eb); bottom = INK(0x694abd); }
    surface(x,y,256,256,18,18,top,bottom);
    for (int j=-220;j<=220;++j) for (int i=-220;i<=220;++i) {
        float d = sqrtf((float)(i*i+j*j));
        if (d>220) continue;
        float light = fabsf(0.8f*i+0.6f*j)/max(d,1.f);
        float grain = .045f*(1+sinf(1.3f*d));
        uint32_t disc = tint(0x121124,0x7b7c98,grain + 0.42f*powf(light,16));
        uint32_t *p = (uint32_t *)pixels + (2*y+256+j)*PC_WIDTH + 2*x+256+i;
        if (d<72) disc = tint(*p,0xffffff,0.16f);
        *p = tint(*p,disc,220-d);
    }
    waveform(x+114,y+128,INK(0x15152b));
}

static void now_playing(const struct screen *u)
{
    const struct px_player_snapshot *p = u->playback;
    int loaded = !!u->track->key[0];
    int playing = !p->paused && (p->state == PX_PLAYER_PLAYING || p->state == PX_PLAYER_LOADING);
    int x = 88, y = 117;
    blend_surface(x-4,y,264,264,21,21,INK(0x141029),INK(0x141029),59);
    if (u->cover) {
        GdiFlush();
        for (int j=0;j<512;++j) {
            int dy = 36-min(j,511-j), inset = dy>0 ? 36-(int)sqrtf(36*36-dy*dy) : 0;
            memcpy(pixels+((2*y+j)*PC_WIDTH+2*x+inset)*4,u->cover+(j*512+inset)*4,(512-2*inset)*4);
        }
    } else vinyl(x,y);
    panel(17,392,398,275,26,0);
    char line[360];
    if (loaded) {
        snprintf(line,sizeof line,"%s   ·   %s",u->track->artist,u->track->album);
        label(35,401,362,42,COMPACT,look->text,u->track->title,DT_CENTER);
        label(36,442,360,25,SMALL,look->secondary,line,DT_CENTER);
        unsigned length = p->duration_ms, elapsed = p->elapsed_ms;
        int pos = !length ? 0 : (int)(340ull*min(length,elapsed)/length);
        round_box(46,480,340,5,2,look->line);
        if (pos>4) round_box(46,480,pos,5,2,look->accent);
        round_box(41+pos,477,11,11,5,look->accent);
        duration(line,elapsed);
        label(45,488,78,24,MICRO,look->secondary,line,DT_LEFT);
        duration(line,length);
        label(309,488,78,24,MICRO,look->secondary,line,DT_RIGHT);
        label(100,488,232,24,MICRO,p->state==PX_PLAYER_ERROR ? look->warning : look->accent,u->status,DT_CENTER);
    } else {
        label(35,409,362,39,COMPACT,look->text,u->syncing ? "Connecting…" :
              u->total ? "Choose a song" : "Connect to Plex",DT_CENTER);
        label(37,453,358,60,SMALL,look->secondary,u->status,DT_CENTER|DT_WORDBREAK);
    }
    const wchar_t symbols[] = {0xe8b1,0xe892,playing ? 0xe769 : 0xe768,0xe893,0xe8ed};
    for (int i=0;i<BUTTONS;++i) {
        int cx = 216+(i-2)*73, cy = 545, active = u->cursor==i, r = i == TOGGLE ? 30 : 23;
        int on = (i == SHUFFLE && u->shuffle) || (i == REPEAT && u->repeat);
        if (active || i==TOGGLE || on)
            round_box(cx-r,cy-r,2*r,2*r,r,active ? look->focus : look->key);
        icon(cx,cy,symbols[i],active ? look->on_focus : on || i == TOGGLE ? look->accent : look->text,i == TOGGLE);
        if (on) round_box(cx-3,cy+26,6,6,3,look->accent);
    }
    icon(52,601,u->volume ? 0xe995 : 0xe74f,look->secondary,0);
    round_box(79,598,249,5,2,look->line);
    int volume = (249*u->volume)/100;
    if (volume >= 5) round_box(79,598,volume,5,2,look->accent);
    round_box(74+volume,595,11,11,5,look->accent);
    snprintf(line,sizeof line,"%d%%",u->volume);
    label(331,587,62,27,MONO,look->secondary,line,DT_RIGHT);
    label(26,628,380,26,MONO,look->secondary,u->pad ?
          "X   Library       Y   Settings       LB / RB   Tabs" :
          "X   Library       Y   Settings       Tab   Switch tab",DT_CENTER);
}

const uint8_t *view_draw(const struct screen *u)
{
    style = u->style;
    look = palettes+style;
    face = fonts[is_glass(style)];
    GdiFlush();
    if (is_glass(style)) make_glass(style == LIQUID_GLASS_DARK);
    if (is_coast(style)) coast_background();
    else if (is_glass(style) && glass) memcpy(pixels,glass->full,sizeof glass->full);
    else box(0,0,432,768,0,look->background);
    heading(u);
    if (u->page == SETTINGS) settings_view(u);
    else if (u->page == NOW_PLAYING) now_playing(u);
    else if (u->page == KEYBOARD || u->page == LETTERS) keyboard_view(u);
    else list_view(u);
    footer(u);
    GdiFlush();
    return pixels;
}
