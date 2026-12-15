/* Native-resolution tropical menu backgrounds. SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include "palms.h"

/* Sky and silhouettes go directly into the framebuffer. Controls use GDI
 * colors. A nonzero moon adds the night sky and a low horizon glow. */
static const struct coast_palette {
    uint32_t sky[5], glow, light, shade, near_ink, far_ink, moon;
    COLORREF panel_end, focus_top, focus_end, badge;
} shores[MENU_STYLES] = {
    [GOLDEN_HOUR] = {
        {0x495db4,0x9f70b7,0xed819e,0xffb567,0xffd793},
        0xffad87,0xffe3ab,0x292451,0x492859,0x89517b,0,
        INK(0xffe6db),INK(0x52296c),INK(0x862c63),INK(0x95406d)
    },
    [VICE_PINK] = {
        {0xaf3095,0xce3e9c,0xe34b99,0xf4548b,0xff7497},
        0xff8bb0,0xffedcb,0x680d60,0x8e206f,0xc03789,0,
        INK(0x350e43),INK(0xfff3ec),INK(0xffc4d7),INK(0xffb4d2)
    },
    [GOLDEN_HOUR_DARK] = {
        {0x091333,0x313268,0x503464,0x86445b,0x190f26},
        0x6d549b,0xff9656,0x050922,0x090a21,0x211937,0xffdda1,
        INK(0x0d1124),INK(0xffd891),INK(0xffa35e),INK(0xffebbf)
    },
    [VICE_PINK_DARK] = {
        {0x1b072b,0x4c154d,0x61184b,0x8d1d54,0x190921},
        0xbb267c,0xff3986,0x0e0318,0x10041a,0x360c32,0xffc8e2,
        INK(0x100818),INK(0xff9bca),INK(0xff5c9b),INK(0xffc4df)
    }
};

static int is_coast(enum menu_style s)
{
    return s == GOLDEN_HOUR || s == VICE_PINK || s == GOLDEN_HOUR_DARK || s == VICE_PINK_DARK;
}

/* Keep one background in memory. Changing the selection within a menu only
 * requires copying this buffer before drawing the controls. */
static uint32_t *coast;
static enum menu_style coast_style;

static void destroy_coast(void)
{
    free(coast);
    coast = NULL;
}

/* Keep the crescent above the title, even on the longest system names. */
static void moonlight(uint32_t color)
{
    for (int y = 0; y < 180; ++y) for (int x = 346; x < 566; ++x) {
        float dx = x-456, dy = y-74;
        float d = sqrtf(dx*dx+dy*dy);
        float cut = sqrtf((dx-13)*(dx-13)+(dy+12)*(dy+12));
        uint32_t *pixel = coast+y*PC_WIDTH+x;
        float halo = unit(1-d/104);
        *pixel = tint(*pixel,color,.22f*halo*halo);
        *pixel = tint(*pixel,color,unit(32-d)*unit(cut-31));
    }
    /* Fixed star positions keep the sky still when switching themes. */
    static const int stars[][3] = {
        {306,45,2},{329,97,1},{375,70,1},{407,24,1},{509,128,2},
        {539,52,1},{594,97,2},{673,118,1},{790,175,2},{818,257,1},
        {359,201,1},{407,237,2},{471,184,1},{558,164,1},{724,254,1}
    };
    for (size_t i = 0; i < sizeof stars/sizeof *stars; ++i) {
        int x = stars[i][0], y = stars[i][1], r = stars[i][2];
        for (int j = -r; j <= r; ++j) for (int k = -r; k <= r; ++k) {
            uint32_t *pixel = coast+(y+j)*PC_WIDTH+x+k;
            *pixel = tint(*pixel,color,(r == 1 ? .55f : .95f)*unit(1-(j*j+k*k)/(r*r+1.f)));
        }
    }
}

static void paint_coast(const struct coast_palette *p)
{
    /* Top to bottom, in RGB order. The warm glow behind the crown sits
     * off-center so long shelf titles have a quiet area on the left. */
    const uint32_t *sky = p->sky;
    for (int y = 0; y < PC_HEIGHT; ++y) {
        int step = y/(PC_HEIGHT/4);
        uint32_t base = mix(sky[step],sky[step+1],y%(PC_HEIGHT/4),PC_HEIGHT/4);
        float dy = (y-306)/339.0f;
        float horizon = unit(1-fabsf(y-1260.f)/260);
        if (p->moon) base = tint(base,p->light,horizon*horizon*.62f);
        for (int x = 0; x < PC_WIDTH; ++x) {
            float dx = (x-619)/443.0f;
            float glow = unit(1-dx*dx-dy*dy);
            uint32_t c = tint(base,p->glow,glow*glow*.84f);
            uint32_t *pixel = coast + y*PC_WIDTH+x;
            *pixel = tint(c,p->light,glow*glow*glow*glow*.48f);
        }
    }
    uint32_t near_ink = p->near_ink, far_ink = p->far_ink;
    palm_tree(coast,266,135,675,125,51,far_ink,14);
    palm_tree(coast,314,98,690,96,70,far_ink,27);
    palm_tree(coast,377,48,751,82,120,near_ink,47);
    palm_tree(coast,34,584,220,-29,93,far_ink,34);
    palm_tree(coast,99,644,175,-26,53,near_ink,71);
    palm_tree(coast,418,627,211,26,79,near_ink,8);
    for (int y = 0; y < 342; ++y) {
        float strength = unit((341-y)/80.f);
        for (int x = 0; x < 650; ++x) {
            uint32_t *pixel = coast + y*PC_WIDTH+x;
            *pixel = tint(*pixel,p->shade,
                          strength*unit((650-x)/225.f)*.53f);
        }
    }
    if (p->moon) moonlight(p->moon);
}

static void coast_background(void)
{
    if (!coast || coast_style != style) {
        if (!coast) coast = malloc(PC_HEIGHT*PC_WIDTH*sizeof *coast);
        if (coast) {
            coast_style = style;
            paint_coast(&shores[style]);
        }
    }
    if (coast) memcpy(pixels,coast,PC_HEIGHT*PC_WIDTH*sizeof *coast);
    else surface(0,0,432,768,0,0,INK(shores[style].sky[0]),INK(shores[style].sky[4]));
}

static void coast_panel(int x, int y, int w, int h, int r, int selected)
{
    const struct coast_palette *p = &shores[style];
    COLORREF top = selected ? p->focus_top : look->panel;
    COLORREF bottom = selected ? p->focus_end : p->panel_end;
    blend_surface(x,y+2,w,h,r,r,INK(0x381134),INK(0x381134),45);
    blend_surface(x,y,w,h,r,r,top,bottom,selected ? 256 : 245);
}
