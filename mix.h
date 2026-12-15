/* SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include <stdint.h>

static uint32_t mix(uint32_t a, uint32_t b, int t, int end)
{
    unsigned k = (unsigned)(t < 0 ? 0 : t > end ? end : t) * 256 / end;
    uint32_t rb = ((a & 0xff00ff) * (256-k) + (b & 0xff00ff) * k) >> 8;
    uint32_t g = ((a & 0x00ff00) * (256-k) + (b & 0x00ff00) * k) >> 8;
    return (rb & 0xff00ff) | (g & 0xff00);
}
