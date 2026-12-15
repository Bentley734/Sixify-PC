/* Coconut palm silhouettes for the cached phone backgrounds.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once

static float palm_jitter(unsigned *seed)
{
    *seed = *seed * 1664525u + 1013904223u;
    return (int)(*seed >> 16) / 32768.0f - 1.0f;
}

/* A tapered stroke with a one-pixel antialiased edge. Sample the nearest
 * point along the axis, interpolating the radius there in framebuffer units. */
static void palm_stroke(uint32_t *buffer, uint32_t color, float x, float y,
                        float u, float v, float r, float end)
{
    float dx = 2*(u-x), dy = 2*(v-y);
    float inv = 1.0f / fmaxf(dx*dx + dy*dy, 0.0001f);
    x = 2*x - 0.5f;
    y = 2*y - 0.5f;
    float pad = 2*fmaxf(r,end) + 1;
    int left = (int)fmaxf(0, fminf(x,x+dx) - pad);
    int top = (int)fmaxf(0, fminf(y,y+dy) - pad);
    int right = (int)fminf(PC_WIDTH-1, fmaxf(x,x+dx) + pad);
    int bottom = (int)fminf(PC_HEIGHT-1, fmaxf(y,y+dy) + pad);
    for (int j = top; j <= bottom; ++j) for (int i = left; i <= right; ++i) {
        float a = i-x, b = j-y;
        float t = unit((a*dx + b*dy)*inv);
        a -= t*dx;
        b -= t*dy;
        float radius = 2*(r + (end-r)*t);
        float cover = fminf(2*radius, radius + 0.5f - sqrtf(a*a + b*b));
        if (cover > 0) {
            uint32_t *p = buffer + j*PC_WIDTH + i;
            *p = cover >= 1 ? color : tint(*p,color,cover);
        }
    }
}

static void palm_tree(uint32_t *buffer, float x, float y, float length, float lean,
                      float size, uint32_t color, unsigned seed)
{
    if (size <= 0) return;
    float mirror = seed & 1 ? -1.0f : 1.0f;
    seed = (seed ^ 0x97237b85u) * 0x9e3779b9u;
    float bend = 0.5f*lean + size*0.22f*palm_jitter(&seed);
    float px = x, py = y, radius = size*0.034f;
    for (int i = 1; i <= 28 && length > 0; ++i) {
        float t = i/28.0f, q = t*t;
        float u = x + lean*t + bend*t*(1-t), v = y + length*t;
        float r = size*(0.022f + 0.016f*t + 0.014f*q*q*q*q + 0.0015f*palm_jitter(&seed));
        palm_stroke(buffer,color,px,py,u,v,radius,r);
        px = u; py = v; radius = r;
    }

    /* Quadratic midribs, from the young upright spears down to the
     * older hanging fronds. The final column scales each spray's fullness. */
    static const float fronds[][5] = {
        {-0.04f,-0.42f,-0.25f,-0.64f,0.53f}, {0.02f,-0.44f,0.22f,-0.57f,0.47f},
        {-0.23f,-0.73f,-0.78f,-0.35f,0.91f}, {0.27f,-0.70f,0.63f,-0.45f,0.77f},
        { 0.49f,-0.55f, 0.95f,-0.10f,0.91f}, {-0.63f,-0.46f,-0.99f,0.13f,1.00f},
        { 0.66f,-0.28f, 0.91f, 0.34f,0.96f}, {-0.61f,-0.08f,-0.68f,0.54f,0.91f},
        { 0.43f,-0.01f, 0.41f, 0.60f,0.78f}, {-0.27f, 0.02f,-0.22f,0.52f,0.65f}
    };
    float tilt = 0.12f*palm_jitter(&seed);
    for (unsigned k = 0; k < sizeof fronds / sizeof *fronds; ++k) {
        const float *f = fronds[k];
        float span = size*(1 + 0.09f*palm_jitter(&seed));
        float cx = mirror*span*f[0], cy = span*(f[1] + 0.07f*palm_jitter(&seed)) + tilt*cx;
        float ex = mirror*span*f[2], ey = span*(f[3] + 0.08f*palm_jitter(&seed)) + tilt*ex;
        float width = span*f[4], sign = ex < 0 ? -1.0f : 1.0f;
        int steps = (int)((14 + 18*unit(size/100))*f[4]);
        px = x; py = y; radius = width*0.021f;
        for (int i = 1; i <= steps; ++i) {
            float t = (i + (i == steps ? 0 : 0.20f*palm_jitter(&seed))) / steps;
            float u = x + t*(2*(1-t)*cx + t*ex), v = y + t*(2*(1-t)*cy + t*ey);
            float r = width*0.021f*(1-t);
            palm_stroke(buffer,color,px,py,u,v,radius,r);
            float dx = u-px, dy = v-py;
            px = u; py = v; radius = r;
            if (t < 0.06f || t >= 1) continue;
            float inv = 1.0f/fmaxf(0.001f,sqrtf(dx*dx + dy*dy));
            dx *= inv; dy *= inv;
            /* The nearer leaflets hang below the rib. Those on the far side
             * are foreshortened. Both bend with gravity toward the tips. */
            float fan = sqrtf(4*t*(1-t))*(1.18f-0.55f*t);
            for (int side = -1; side <= 1; side += 2) {
                float reach = width*fan*(0.17f + 0.045f*palm_jitter(&seed));
                float along = reach*(0.32f + 0.58f*t + 0.13f*palm_jitter(&seed));
                float across = sign*reach*(side > 0 ? 0.81f : -0.58f);
                float a = along*dx - across*dy, b = along*dy + across*dx;
                float mx = u + a*0.61f, my = v + b*0.55f;
                float thick = width*fan*0.019f;
                palm_stroke(buffer,color,u,v,mx,my,thick,thick*0.61f);
                palm_stroke(buffer,color,mx,my,u+a,v+b+reach*0.29f,thick*0.61f,0);
            }
        }
    }
}
