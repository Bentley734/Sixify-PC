/* Deterministic decoder interruptions, no devices, game or network.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include "../player.c"
#ifdef NDEBUG
#error This test needs assertions enabled.
#endif
#include <assert.h>

static int16_t sample_at(uint64_t i)
{
    return (int16_t)((i * 37 % 30000) + 1);
}

/* Fill as fast as a decoder with available input. Pause it for 900 ms
 * every five seconds, including across multiple wraps of the stereo ring. */
static unsigned interrupted(unsigned frames)
{
    uint64_t seq = sequence, consumed = 0;
    unsigned gaps = 0, short_blocks = 0;
    float buf[BLOCK*2];
    int16_t out[960];
    discard_audio();
    for (unsigned i = 0; i < 60 * RATE; i += frames) {
        unsigned within = i % (5 * RATE);
        if (within < RATE || within >= RATE + 900 * RATE / 1000) {
            while (written - played + BLOCK <= CAPACITY) {
                uint64_t start = written;
                for (unsigned k = 0; k < BLOCK; ++k) {
                    buf[2*k] = sample_at(start+k) / 32768.f;
                    buf[2*k+1] = -buf[2*k];
                }
                assert(enqueue(&seq, buf, BLOCK));
            }
        }
        size_t got = px_player_pull(out, frames);
        if (got < frames) ++short_blocks;
        gaps += frames - (unsigned)got;
        for (size_t j = 0; j < got; ++j, ++consumed) {
            assert(out[2*j] == sample_at(consumed));
            assert(out[2*j+1] == -sample_at(consumed));
        }
        assert(played == consumed);
    }
    printf("%u-frame pulls, 60s, 12 x 900ms decoder stalls: %u short blocks, %u missing frames\n",
           frames, short_blocks, gaps);
    return gaps;
}

int main(void)
{
    assert(!px_player_init());
    unsigned lost = interrupted(256);
    lost += interrupted(480);
    px_player_shutdown();
    return lost != 0;
}
