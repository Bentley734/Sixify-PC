/* Exercise a fixed-rate sink with bursts, status reads, pause and starvation.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include "../player.c"
#ifdef NDEBUG
#error This test needs assertions enabled.
#endif
#include <assert.h>
#include <stdio.h>

static void check_pcm(void)
{
    uint64_t seq = sequence;
    enum { frames = 480 };
    int16_t pcm[2*frames];
    float signal[2*BLOCK];
    const unsigned hz[2] = {997, 713};
    unsigned crossings[2] = {0};
    int previous[2] = {0};
    discard_audio();
    for (unsigned i=0; i<8*RATE/frames; ++i) {
        while (written - played < PREBUFFER) {
            uint64_t offset = written;
            for (unsigned k=0; k<BLOCK; ++k)
                for (unsigned c=0; c<2; ++c)
                    signal[2*k+c] = (float)(.66*sin(6.283185307179586*hz[c]*(offset+k)/RATE));
            assert(enqueue(&seq,signal,BLOCK));
        }
        AcquireSRWLockShared(&lock);
        size_t n = px_player_pull(pcm,frames);
        ReleaseSRWLockShared(&lock);
        assert(n==frames);
        for (unsigned k=0;k<frames;++k)
            for (unsigned c=0;c<2;++c) {
                int v=pcm[2*k+c];
                if (previous[c]<=0 && v>0) ++crossings[c];
                previous[c]=v;
            }
    }
    assert(played == 8*RATE && !underruns && !busy_pulls);
    for (unsigned c=0; c<2; ++c) assert(crossings[c] == hz[c] * 8);
    puts("Passed 800 uninterrupted Windows blocks at 48 kHz, 997/713 Hz stereo");
}

static void check_recovery(void)
{
    uint64_t seq = sequence;
    float buf[2*BLOCK] = {0};
    int16_t out[2*BLOCK];
    discard_audio();
    for (unsigned i=0; i<PREBUFFER/BLOCK; ++i) {
        assert(!px_player_pull(out,256) && !underruns);
        assert(enqueue(&seq,buf,BLOCK));
    }
    for (unsigned i=0; i<PREBUFFER/BLOCK; ++i)
        assert(px_player_pull(out,BLOCK)==BLOCK);
    buf[0] = .25f;
    assert(enqueue(&seq,buf,1));
    px_player_pause(1);
    assert(!px_player_pull(out,256) && !underruns);
    px_player_pause(0);
    assert(!px_player_pull(out,256) && underruns==1 && played==PREBUFFER);
    struct px_player_snapshot stats;
    for (unsigned j=0; j<REBUFFER/BLOCK; ++j) {
        if (j == PREBUFFER/BLOCK) {
            px_player_pause(1);
            px_player_snapshot(&stats);
            assert(stats.state == PX_PLAYER_PAUSED);
            px_player_pause(0);
        }
        px_player_snapshot(&stats);
        assert(stats.state == PX_PLAYER_LOADING);
        assert(!px_player_pull(out,256) && underruns==1 && played==PREBUFFER);
        assert(enqueue(&seq,buf,BLOCK));
    }
    assert(px_player_pull(out,256)==256 && out[0]==8192 && out[2]==8192);
    px_player_snapshot(&stats);
    assert(stats.state == PX_PLAYER_PLAYING);
    assert(stats.underruns==1 && stats.buffered_ms==(REBUFFER+1-256)*1000/RATE);
    assert(!stats.busy_pulls);
    while (written - played >= 256) assert(px_player_pull(out,256)==256);
    assert(!px_player_pull(out,256) && underruns==2);
    eof = 1;
    assert(px_player_pull(out,256)==1);
    assert(!px_player_pull(out,256) && underruns==2);
    puts("Passed pause, one underrun per stall, partial block recovery and EOF drain");
}

int main(void)
{
    assert(!px_player_init());
    int16_t pcm[512];
    assert(!px_player_pull(pcm,256) && !underruns);
    check_pcm();
    check_recovery();
    discard_audio();
    float samples[2*BLOCK];
    for(unsigned i=0;i<BLOCK;i++) {
        samples[i*2]=1.25f;
        samples[i*2+1]=-1.25f;
    }
    uint64_t seq = sequence;
    assert(enqueue(&seq,samples,BLOCK));
    assert(!px_player_pull(pcm,256));
    eof=1; /* Short tracks flush even below pre-roll. */
    px_player_volume(50);
    assert(px_player_pull(pcm,256)==256 && pcm[0]==20480 && pcm[1]==-20480);
    px_player_volume(100);
    assert(px_player_pull(pcm,256)==256 && pcm[0]==32767 && pcm[1]==-32768);
    px_player_shutdown();
    puts("Passed pre-roll, volume before clipping, and short track drain");
}
