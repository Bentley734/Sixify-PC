/* Test the phone state machine and native frames using a synthetic catalog.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include <assert.h>
#include "../app.c"

static int win_sink, failed;
static uint64_t requests;
static struct px_player_snapshot mock;
int windows_audio(int enable)
{
    win_sink = enable && !failed;
    return enable && failed ? -1 : 0;
}
void px_player_snapshot(struct px_player_snapshot *p) { *p=mock; }
void px_player_shutdown(void) {}
int px_player_init(void) { return 0; }
void px_player_volume(int v) { mock.volume=v; }
void px_player_pause(int pause)
{
    mock.paused=pause;
    mock.state=pause ? PX_PLAYER_PAUSED : PX_PLAYER_PLAYING;
}
void px_player_stop(void) { mock.state=PX_PLAYER_STOPPED; mock.paused=0; }
int px_player_play(const struct px_server *s,const struct px_track *t)
{
    assert(s->url[0] && t->key[0]);
    mock.state=PX_PLAYER_PLAYING;
    mock.paused=0;
    mock.request_seq=++requests;
    mock.elapsed_ms=73000;
    mock.buffered_ms=5380;
    mock.duration_ms=t->duration_ms;
    return 0;
}
int px_art_load(const struct px_server *s,const char *path,uint8_t *pixels)
{
    (void)s; (void)path; (void)pixels;
    return -1;
}
void px_catalog_free(struct px_catalog *c)
{
    free(c->tracks);
    memset(c,0,sizeof *c);
}
int px_catalog_load(const char *file,struct px_catalog *out,char *err,size_t cap)
{
    (void)file; (void)err; (void)cap;
    static const char *const titles[] = {"Ocean Drive","Afterglow","Fast Lane","Low Tide",
        "Night Swim","Palm Reader","South Beach","Sundown","Waves"};
    static const char *const artists[] = {"Amélie Vale","Amélie Vale","Coastal Club","Day Break",
        "Isla Cruz","Mika Rivera","Neon Echo","Palm Avenue","Sloane"};
    out->count=ARRAYSIZE(titles);
    out->tracks=calloc(out->count,sizeof *out->tracks);
    assert(out->tracks);
    for (size_t i=0; i<out->count; ++i) {
        struct px_track *t=out->tracks+i;
        snprintf(t->key,sizeof t->key,"%zu",i+1);
        strcpy(t->title,titles[i]);
        strcpy(t->artist,artists[i]);
        strcpy(t->album,i<2 ? "Silver Palms" : titles[i]);
        strcpy(t->genre,i%2 ? "Pop" : "Electronic");
        t->index=i+1;
        t->duration_ms=205000+i*6500;
    }
    strcpy(out->source,"Music");
    strcpy(out->server.url,"https://plex.test");
    return 0;
}

static void frame(const char *name)
{
    char path[80];
    snprintf(path,sizeof path,"%s-%d.bgra",name,ui.style);
    const uint8_t *pixels=draw();
    FILE *f=fopen(path,"wb");
    assert(f && fwrite(pixels,4,PC_WIDTH*PC_HEIGHT,f)==PC_WIDTH*PC_HEIGHT);
    assert(!fclose(f));
}

int main(void)
{
    now=3000;
    wcscpy(prefs,L"settings.txt");
    wcscpy(lineup,L"queue.txt");
    assert(view_init());
    online=1;
    preferences();
    assert(!ui.desktop && ui.style==VICE_PINK_DARK);
    const char *bad_icons[] = {""," 9"," -1"," 5x"," 99"," 1 2","\n3"};
    for (size_t i=0; i<ARRAYSIZE(bad_icons); ++i) {
        FILE *f = _wfopen(prefs,L"wb");
        assert(f && fprintf(f,"Plexify-PC 1\n4 1 65 1 1%s\n",bad_icons[i])>0);
        assert(!fclose(f));
        ui.icon_choice = 2;
        preferences();
        assert(ui.icon_choice==0 && icon_style(&ui)==GOLDEN_HOUR && ui.volume==65);
    }
    for (int route=0; route<3; ++route) {
        FILE *f = _wfopen(prefs,L"wb");
        assert(f && fprintf(f,"Plexify-PC 1\n%d %d 65 1 1\n",GOLDEN_HOUR,route)>0);
        assert(!fclose(f));
        ui.volume=100;
        preferences();
        assert(ui.style==GOLDEN_HOUR && ui.volume==65 && ui.shuffle && ui.repeat);
        save(0);
        int saved=-1;
        f=_wfopen(prefs,L"rb");
        assert(f && fscanf(f,"Plexify-PC 1 %*d %d",&saved)==1 && saved==1);
        assert(!fclose(f));
    }
    ui.shuffle=ui.repeat=0;
    ui.volume=100;
    save(0);
    preferences();
    ui.style=IPHONE;
    snprintf(library_message,sizeof library_message,"Add mods/Plexify/plex.txt with your Plex URL and token.");
    frame("empty");
    start_sync();
    assert(WaitForSingleObject(sync_job.thread,5000)==WAIT_OBJECT_0);
    publish_catalog();
    navigate(ACTION);
    assert(page==LIBRARY && view_count==8);
    navigate(ACCEPT);
    assert(view_kind==ALBUMS && view_count==1);
    navigate(ACCEPT);
    assert(view_kind==SONGS && view_count==2 && view[0]==0);
    navigate(ACTION);
    navigate(DOWN); navigate(ACTION);
    assert(queue_count==2);
    change_page(QUEUE); navigate(EXTRA); navigate(DOWN); navigate(ACCEPT);
    assert(!strcmp(queue[0].text,"2") && !ui.moving);
    queue_count=0;
    restore_queue();
    assert(queue_count==2 && !strcmp(queue[1].text,"1"));
    frame("queue"); navigate(UP);
    navigate(ACTION);
    assert(queue_count==1);
    change_page(LIBRARY); navigate(ACCEPT); poll_audio();
    assert(page==NOW_PLAYING && win_sink && !strcmp(current.key,"2"));
    assert(!strcmp(play_status(),"Playing on Windows"));
    failed=1; poll_audio();
    assert(!win_sink && !strcmp(play_status(),"Windows audio unavailable"));
    failed=0; poll_audio();
    assert(win_sink && !audio_error);
    navigate(PAUSE_SONG); poll_audio(); assert(!win_sink);
    navigate(PAUSE_SONG); poll_audio(); assert(win_sink);
    change_page(SETTINGS);
    assert(SETTINGS_COUNT==5 && selected[SETTINGS]==STYLE);
    navigate(DOWN); assert(selected[SETTINGS]==APP_ICON);
    navigate(LEFT); assert(icon_style(&ui)==VICE_PINK_DARK && ui.style==IPHONE);
    navigate(RIGHT); assert(!ui.icon_choice && icon_style(&ui)==IPHONE);
    navigate(DOWN); navigate(LEFT);
    assert(selected[SETTINGS]==LEVEL && ui.volume==95);
    navigate(RIGHT); navigate(DOWN); assert(selected[SETTINGS]==SYNC);
    navigate(DOWN); assert(selected[SETTINGS]==STOP);
    navigate(DOWN); assert(selected[SETTINGS]==STYLE);
    assert(ui.volume==100 && win_sink && requests==1);
    mock.finished_seq=mock.request_seq;
    mock.state=PX_PLAYER_ENDED;
    poll_audio();
    assert(!queue_count && !strcmp(current.key,"1"));
    note[0]=0;
    for (unsigned style=0;style<MENU_STYLES;++style) {
        assert(ui.style==style);
        change_page(SETTINGS);
        frame("settings");
        selected[SETTINGS]=APP_ICON;
        frame("icon");
        selected[SETTINGS]=LEVEL;
        frame("volume");
        selected[SETTINGS]=STYLE;
        change_page(NOW_PLAYING);
        frame("now");
        change_page(LIBRARY);
        if (style==0) {
            navigate(BACK); navigate(BACK); navigate(LEFT);
            assert(!nested() && view_kind==SONGS && view_count==9);
        }
        selected[LIBRARY]=3;
        frame("library");
        navigate(PICK_STYLE);
    }
    assert(ui.style==IPHONE);
    navigate(NEXT_PAGE); assert(selected[LIBRARY]==8);
    navigate(EXTRA); assert(page==LETTERS); keyboard_input('F');
    assert(view_count==1 && !strcmp(catalog.tracks[view[0]].title,"Fast Lane"));
    navigate(BACK); assert(view_count==9);
    navigate(NEXT_TAB); navigate(ACCEPT);
    assert(page==KEYBOARD);
    keyboard_input('P'); keyboard_input('A'); keyboard_input('L'); keyboard_input('M');
    frame("keyboard");
    navigate(GO); assert(view_count==4);
    frame("search");
    change_page(SETTINGS);
    adjust(STYLE,-1); assert(ui.style==VICE_PINK_DARK);
    plexify_desktop(); preferences();
    assert(ui.style==VICE_PINK_DARK && ui.desktop);
    adjust(LEVEL,-1); assert(ui.volume==95);
    initialized = visible = 1;
    plexify_pointer(134,702,0);
    assert(page==LIBRARY);
    plexify_pointer(50,141,0);
    assert(view_kind==ARTISTS);
    plexify_pointer(101,195,0);
    assert(view_kind==ALBUMS);
    plexify_pointer(101,195,1);
    assert(view_kind==ARTISTS);
    plexify_pointer(370,725,0);
    plexify_pointer(250,146,0);
    assert(page==SETTINGS && ui.style==IPHONE);
    plexify_pointer(375,499,0);
    assert(ui.style==VICE_PINK_DARK);
    plexify_pointer(120,200,0);
    assert(selected[SETTINGS]==APP_ICON && ui.icon_choice==1);
    plexify_pointer(ICON_LEFT+5*ICON_STRIDE+20,ICON_TOP+20,0);
    assert(icon_style(&ui)==GOLDEN_HOUR && ui.style==VICE_PINK_DARK);
    navigate(PICK_STYLE);
    assert(icon_style(&ui)==GOLDEN_HOUR && ui.style==IPHONE);
    plexify_pointer(ICON_LEFT+20,ICON_TOP+20,0);
    assert(!ui.icon_choice && icon_style(&ui)==IPHONE);
    plexify_pointer(120,254,0);
    assert(selected[SETTINGS]==LEVEL && ui.volume==90);
    plexify_pointer(320,254,0);
    assert(ui.volume==95);
    plexify_pointer(49,716,0);
    plexify_pointer(345,36,0);
    assert(page==NOW_PLAYING);
    plexify_pointer(200,587,0);
    assert(ui.volume==50 && page==NOW_PLAYING);
    plexify_pointer(200,587,2);
    assert(ui.volume==55);
    ui.desktop=0; preferences(); assert(ui.volume==55);
    stop_music(); poll_audio();
    assert(!win_sink);
    px_catalog_free(&catalog); free(sequence); free(view); view_destroy();
    puts("Passed app navigation, queue, search, saved themes, Windows playback, legacy preferences and desktop controls");
    return 0;
}


