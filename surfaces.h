/* Native BGRX menu surfaces. SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include <math.h>
#include "mix.h"

/* Convert between a GDI COLORREF and a word in the top-down framebuffer. */
#define INK(c) RGB(((c) >> 16) & 255, ((c) >> 8) & 255, (c) & 255)

static float unit(float v) { return v < 0 ? 0 : v > 1 ? 1 : v; }
static uint32_t tint(uint32_t c, uint32_t color, float amount)
{
    return mix(c,color,(int)(unit(amount)*256),256);
}

/* Antialiased corners and a vertical gradient, in logical phone coordinates.
 * A zero top or bottom radius allows several rows to form a single group. */
static void blend_surface(int x, int y, int w, int h, int top, int bottom,
                          COLORREF first, COLORREF last, int alpha)
{
    GdiFlush();
    for (int j = 0; j < 2*h; ++j) {
        uint32_t *row = (uint32_t *)pixels + (2*y+j)*PC_WIDTH + 2*x;
        uint32_t c = mix(INK(first),INK(last),j,2*h);
        float radius = 2*(j < h ? top : bottom);
        float dy = radius - (min(j,2*h-1-j)+0.5f);
        float inset = dy > 0 ? radius - sqrtf(radius*radius - dy*dy) : 0;
        int left = (int)inset, right = 2*w-left-1;
        float coverage = (1-(inset-left))*(alpha/256.0f);
        row[left] = tint(row[left],c,coverage);
        row[right] = tint(row[right],c,coverage);
        if (alpha == 256) {
            for (int i = left+1; i < right; i++) row[i] = c;
        } else {
            for (int i = left+1; i < right; i++) row[i] = mix(row[i],c,alpha,256);
        }
    }
}

static void surface(int x, int y, int w, int h, int top, int bottom,
                    COLORREF first, COLORREF last)
{
    blend_surface(x,y,w,h,top,bottom,first,last,256);
}

static void round_box(int x, int y, int w, int h, int r, COLORREF color)
{
    surface(x,y,w,h,r,r,color,color);
}

/* A soft background sampled by the refracting edge of each glass panel.
 * Each variant builds its sharp and frosted layers on first use.
 * Scrolling a list only redraws its panels and labels. */
enum { FROST_W = PC_WIDTH/4, FROST_H = PC_HEIGHT/4 };
struct glass_art {
    uint32_t full[PC_HEIGHT][PC_WIDTH];
    uint32_t frost[FROST_H][FROST_W];
};
static struct glass_art *glass, *glass_cache[2];
static int glass_dark;

static void destroy_glass(void)
{
    for (int i = 0; i < 2; ++i) {
        free(glass_cache[i]);
        glass_cache[i] = NULL;
    }
    glass = NULL;
    glass_dark = 0;
}

static uint32_t wave(uint32_t c, float d, float width, uint32_t light, uint32_t deep)
{
    float t = d / width;
    float k = unit(1.0f-fabsf(t));
    c = tint(c,d < 0 ? deep : light,k*k*0.89f);
    /* A slender specular line above the wide translucent fold. */
    c = tint(c,light,0.48f/(1+d*d*0.024f));
    return tint(c,0xe1fbff,0.85f/(1+d*d*0.85f));
}

/* A long fade on one side of a luminous edge and a short halo on the other. */
static uint32_t night_wave(uint32_t c, float d, float width, uint32_t body, uint32_t edge)
{
    float k = unit(1-fabsf(d)*(d < 0 ? 3.2f : 1.0f)/width);
    c = tint(c,body,k*k*0.86f);
    return tint(c,edge,0.22f/(1+d*d*0.014f) + 0.59f/(1+d*d*0.72f));
}

static void make_glass(int dark)
{
    glass_dark = !!dark;
    glass = glass_cache[glass_dark];
    if (glass) return;
    glass = malloc(sizeof *glass);
    if (!glass) return;
    glass_cache[glass_dark] = glass;
    for (int x = 0; x < PC_WIDTH; x++) {
        float u = x/2.0f;
        float arc = 204 - 0.35f*u - 0.0027f*(u-245)*(u-245) + 0.000014f*(u-245)*(u-245)*(u-245);
        float crest = 352 + 95*sinf(u*0.007f+0.2f) - 0.39f*u;
        float swell = 594 - 0.36f*u - 129*sinf(u*0.0064f-0.8f);
        for (int y = 0; y < PC_HEIGHT; y++) {
            float v = y/2.0f;
            float dx = (u-398)/240, dy = (v-23)/210;
            /* Maintain contrast at the title, long filenames and commands. */
            float shade = unit((314-u)/144)*unit((175-v)/48);
            if (dark) {
                uint32_t c = tint(0x050611,0x221949,unit(1-dx*dx-dy*dy));
                c = night_wave(c,arc-v,142,0x423393,0xab99ff);
                c = night_wave(c,arc+28+0.0009f*(u-392)*(u-392)-v,80,0x173d87,0x67deff);
                c = night_wave(c,v-crest,180,0x30205f,0x9981fc);
                c = night_wave(c,v-swell,226,0x104870,0x59d5ff);
                c = night_wave(c,v-swell-52-(u-100)*0.13f,169,0x242e74,0x789fff);
                c = night_wave(c,774-0.34f*u-v,172,0x382979,0x9b87ff);
                glass->full[y][x] = tint(c,0x050611,0.76f*shade + 0.57f*unit((v-554)/108));
                continue;
            }
            uint32_t c = tint(0x081942,0x147cc2,unit(1-dx*dx-dy*dy));
            c = wave(c,arc-v,125,0x64e4f7,0x14409c);
            c = wave(c,arc+28+0.0009f*(u-392)*(u-392)-v,63,0x288ef5,0x0b2371);
            c = wave(c,v-crest,175,0x2b85ed,0x0c2551);
            c = wave(c,v-swell,224,0x35dfd2,0x163eaf);
            c = wave(c,v-swell-52-(u-100)*0.13f,161,0x2d71cc,0x0e65a3);
            c = wave(c,774-0.34f*u-v,166,0x4978f0,0x1d356d);
            c = tint(c,0x051636,0.80f*shade + 0.69f*unit((v-554)/108));
            glass->full[y][x] = c;
        }
    }
    /* A separable box blur on a quarter-resolution grid. */
    uint32_t tmp[FROST_W*FROST_H];
    for (int y = 0; y < FROST_H; ++y) for (int x = 0; x < FROST_W; ++x) {
        unsigned red = 0, green = 0, blue = 0;
        for (int i = -6; i <= 6; ++i) {
            uint32_t c = glass->full[y*4+2][max(0,min(PC_WIDTH-1,x*4+2+i*4))];
            red += c>>16; green += (c>>8)&255; blue += c&255;
        }
        tmp[y*FROST_W+x] = (red/13<<16) | (green/13<<8) | (blue/13);
    }
    for (int y = 0; y < FROST_H; ++y) for (int x = 0; x < FROST_W; ++x) {
        unsigned red = 0, green = 0, blue = 0;
        for (int j = -6; j <= 6; ++j) {
            uint32_t c = tmp[max(0,min(FROST_H-1,y+j))*FROST_W+x];
            red += c>>16; green += (c>>8)&255; blue += c&255;
        }
        glass->frost[y][x] = (red/13<<16) | (green/13<<8) | (blue/13);
    }
}

/* Rounded glass with an inward-displaced sample along the rim. */
static void lens(int x, int y, int w, int h, int radius, int selected)
{
    if (!glass) {
        COLORREF color = glass_dark ? (selected ? INK(0xe0dfff) : INK(0x171830)) :
                                      (selected ? INK(0xd9f4ff) : INK(0x183968));
        round_box(x,y,w,h,radius,color);
        return;
    }
    GdiFlush();
    int r = 2*radius;
    for (int j = 0; j < 2*h; j++) {
        int sy = y*2+j;
        uint32_t *row = (uint32_t *)pixels + sy*PC_WIDTH + 2*x;
        float dy = r - min(j,2*h-1-j) - 0.5f;
        float t = (float)j/(h*2);
        uint32_t ice = glass_dark && selected ? mix(0xf4f5ff,0xd0d1ff,j,2*h) : 0;
        for (int i = 0; i < 2*w; i++) {
            float dx = r - min(i,2*w-1-i) - 0.5f;
            float dist = dx > 0 && dy > 0 ? sqrtf(dx*dx+dy*dy) : max(dx,dy);
            float d = r - dist;
            if (d < -0.5f) continue;
            int sx = x*2+i;
            float bend = unit(1-d/16);
            float refraction = 31*bend*bend/(float)r;
            int bx = sx + (int)(max(dx,0)*(i<w ? refraction : -refraction));
            int by = sy + (int)(max(dy,0)*(j<h ? refraction : -refraction));
            uint32_t c = glass->frost[by/4][bx/4];
            c = tint(c,glass->full[by][bx],0.12f+0.74f*bend);
            if (glass_dark) {
                c = selected ? tint(c,ice,0.94f) :
                               tint(tint(c,0x0b0d25,0.40f),0xb2adff,0.11f-t*0.08f);
                float gleam = unit((1.6f-d)*0.74f)*(j < h ? 0.45f : 0.20f);
                c = tint(c,0xf0efff,gleam+bend*bend*(selected ? 0.70f : 0.06f));
            } else {
                c = selected ? tint(c,0xf3fdff,0.91f-t*0.12f) :
                               tint(tint(c,0x071636,0.58f),0xb6e2ff,0.17f-t*0.11f);
                float gleam = unit((1.6f-d)*0.74f)*(j < h ? 0.77f : 0.39f);
                c = tint(c,0xfaffff,gleam+bend*bend*(selected ? 0.65f : 0.15f));
            }
            row[i] = tint(row[i],c,d+0.5f);
        }
    }
}
