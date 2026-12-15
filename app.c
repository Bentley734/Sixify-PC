/* Spotiϝy for iFruit. Navigation and playback based on the Plexify 0.2 preview.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include <windows.h>
#include <xinput.h>
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <io.h>
#include "art.h"
#include "ui.h"
#include "windows_audio.h"
#include "quiet_pad.h"

enum { max_queue = 256, max_history = 64 };
struct track_key { char text[32]; };
static struct px_catalog catalog;
static struct px_track current;
static struct px_player_snapshot playback;
static struct screen ui = { .volume=100, .style=VICE_PINK_DARK, .track=&current, .playback=&playback };
static enum page page = NOW_PLAYING;
static enum section browse_section = ARTISTS, view_kind = ARTISTS;
static int selected[TABS] = { [NOW_PLAYING]=TOGGLE };
static char artist_filter[160], album_filter[160], album_artist[160], genre_filter[80];
static char letter_filter, query[73], pending_query[73];
static size_t *view, view_count;
static unsigned random_state;
static uint64_t handled_finish;
static struct track_key queue[max_queue], history[max_history], *sequence;
static size_t queue_count, history_count, sequence_count, sequence_position;
static int initialized, visible, dirty, online, audio_error, grid;
static int video_focus;
static uint64_t video_paused_request;
static ULONGLONG note_until, now;
static char library_message[224], note[128];
static wchar_t prefs[1024], lineup[1024], directory[960];
static HANDLE owner;
static struct {
    HANDLE thread;
    char error[160];
    struct px_catalog next;
} sync_job;
static struct {
    HANDLE thread;
    struct px_server server;
    char path[256];
    uint8_t bytes[PX_ART_BYTES];
} art_job;
static char art_attempt[256];
static uint8_t cover[PX_ART_BYTES];

static void notify(const char *text)
{
    snprintf(note,sizeof note,"%s",text);
    note_until = now + 2200;
    dirty = 1;
}

static int app_paths(void)
{
    HMODULE module;
    wchar_t *dir = directory, lock[1024];
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,(const wchar_t *)&ui,&module)) return 0;
    DWORD n = GetModuleFileNameW(module,dir,ARRAYSIZE(directory));
    if (!n || n >= ARRAYSIZE(directory)) return 0;
    wchar_t *leaf = wcsrchr(dir,L'\\');
    if (!leaf) return 0;
    leaf[1] = 0;
    swprintf(prefs,ARRAYSIZE(prefs),L"%lssettings.txt",dir);
    swprintf(lineup,ARRAYSIZE(lineup),L"%lsqueue.txt",dir);
    swprintf(lock,ARRAYSIZE(lock),L"%lsplayer.lock",dir);
    owner = CreateFileW(lock,GENERIC_WRITE|DELETE,0,NULL,OPEN_ALWAYS,
                        FILE_ATTRIBUTE_TEMPORARY|FILE_FLAG_DELETE_ON_CLOSE,NULL);
    return owner != INVALID_HANDLE_VALUE;
}

/* A settings change before sync must not erase the queue.
 * Keep the old settings layout for rollback. Slot two was the output
 * selector. Write Windows (1) and ignore any previous selection on load. */
static void save(int songs)
{
    const wchar_t *name = songs ? lineup : prefs;
    if (!name[0] || (songs && !catalog.server.url[0])) return;
    wchar_t tmp[1030];
    swprintf(tmp,ARRAYSIZE(tmp),L"%ls.new",name);
    FILE *f = _wfopen(tmp,L"wb");
    if (!f) { notify("Cannot save in this folder"); return; }
    int ok;
    if (songs) {
        ok = fprintf(f,"%s\n",catalog.server.url) > 0;
        for (size_t i=0; i<queue_count && ok; ++i) ok = fprintf(f,"%s\n",queue[i].text)>0;
    } else {
        ok = fprintf(f,"Plexify-PC 1\n%d 1 %d %d %d %d\n",ui.style,
                     ui.volume,ui.shuffle,ui.repeat,ui.icon_choice)>0;
    }
    if (fflush(f) || ferror(f) || _commit(_fileno(f))) ok = 0;
    if (fclose(f)) ok = 0;
    if (!ok || !MoveFileExW(tmp,name,MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)) {
        DeleteFileW(tmp);
        notify("Could not save changes");
    }
}

static void preferences(void)
{
    ui.icon_choice = 0;
    FILE *f = _wfopen(prefs,L"rb");
    if (f) {
        int style, level, shuffle, repeat;
        if (fscanf(f,"Plexify-PC 1 %d %*d %d %d %d",&style,&level,&shuffle,&repeat)==4 &&
            (unsigned)style < MENU_STYLES && (unsigned)level <= 100) {
            ui.style = style;
            ui.volume = level;
            ui.shuffle = !!shuffle;
            ui.repeat = !!repeat;
            /* Old profiles end after repeat. Only accept one optional
             * choice on this same line, without disturbing other settings. */
            char tail[32], digit[2], extra;
            if (fgets(tail,sizeof tail,f) && (strchr(tail,'\n') || feof(f)) &&
                (tail[0]==' ' || tail[0]=='\t') && sscanf(tail," %1[0-8] %c",digit,&extra)==1)
                ui.icon_choice = digit[0]-'0';
        }
        fclose(f);
    }
    px_player_volume(ui.volume);
}

static void restore_queue(void)
{
    FILE *f = _wfopen(lineup,L"rb");
    if (!f) return;
    char line[544];
    if (fgets(line,sizeof line,f)) {
        line[strcspn(line,"\r\n")] = 0;
        if (!strcmp(line,catalog.server.url)) {
            while (queue_count < max_queue && fgets(line,sizeof line,f)) {
                size_t len = strcspn(line,"\r\n");
                line[len] = 0;
                if (len && len < sizeof queue[0].text && strspn(line,"0123456789")==len)
                    memcpy(queue[queue_count++].text,line,len+1);
            }
        }
    }
    fclose(f);
}
static const char *label_for(enum section kind, const struct px_track *track)
{
    switch (kind) {
    case ARTISTS: return track->artist[0] ? track->artist : "Unknown artist";
    case ALBUMS: return track->album[0] ? track->album : "Unknown album";
    case GENRES: return track->genre[0] ? track->genre : "Uncategorized";
    default: return track->title[0] ? track->title : "Untitled track";
    }
}

static const struct px_track *find_track(const char *key)
{
    for (size_t i = 0; i < catalog.count; ++i)
        if (!strcmp(catalog.tracks[i].key, key)) return &catalog.tracks[i];
    return NULL;
}

static int same_group(enum section kind, const struct px_track *first, const struct px_track *second)
{
    return !_stricmp(label_for(kind, first), label_for(kind, second)) &&
           (kind != ALBUMS || !_stricmp(first->artist, second->artist));
}

static int compare_tracks(const void *left, const void *right)
{
    const struct px_track *a = &catalog.tracks[*(const size_t *)left];
    const struct px_track *b = &catalog.tracks[*(const size_t *)right];
    if (page == LIBRARY && album_filter[0]) {
        if (a->disc != b->disc) return a->disc < b->disc ? -1 : 1;
        if (a->index != b->index) return a->index < b->index ? -1 : 1;
    }
    int order = _stricmp(label_for(view_kind, a), label_for(view_kind, b));
    if (!order) order = _stricmp(a->artist, b->artist);
    return order ? order : strcmp(a->key, b->key);
}

static int contains(const char *text, const char *needle)
{
    size_t n = strlen(needle);
    for (; *text; ++text) if (!_strnicmp(text, needle, n)) return 1;
    return 0;
}

static int matches(const struct px_track *track)
{
    if (page == SEARCH)
        return query[0] && (contains(track->title, query) || contains(track->artist, query) ||
                           contains(track->album, query) || contains(track->genre, query));
    if (artist_filter[0] && _stricmp(artist_filter, label_for(ARTISTS, track))) return 0;
    if (genre_filter[0] && _stricmp(genre_filter, label_for(GENRES, track))) return 0;
    if (album_filter[0] && (_stricmp(album_filter, label_for(ALBUMS, track)) ||
                            _stricmp(album_artist, track->artist))) return 0;
    if (!letter_filter) return 1;
    unsigned char first = (unsigned char)label_for(view_kind, track)[0];
    return toupper(first) == letter_filter;
}

static void update_view(void)
{
    free(view);
    view = NULL;
    view_count = 0;
    if (page != LIBRARY && page != SEARCH) return;
    view_kind = page == SEARCH || album_filter[0] || genre_filter[0] ? SONGS :
                artist_filter[0] ? ALBUMS : browse_section;
    if (!catalog.count || (page == SEARCH && !query[0])) return;
    view = malloc(catalog.count * sizeof *view);
    if (!view) {
        notify("Could not open this list");
        return;
    }
    for (size_t i = 0; i < catalog.count; ++i)
        if (matches(&catalog.tracks[i])) view[view_count++] = i;
    int playlist_order = page == LIBRARY && view_kind == SONGS && !album_filter[0] && !genre_filter[0] &&
                         (catalog.server.playlist[0] || catalog.server.playlist_id[0]);
    if (!playlist_order) qsort(view, view_count, sizeof *view, compare_tracks);
    if (view_kind == SONGS || view_count < 2) return;
    size_t unique = 1;
    for (size_t i = 1; i < view_count; ++i) {
        if (!same_group(view_kind, &catalog.tracks[view[unique - 1]], &catalog.tracks[view[i]]))
            view[unique++] = view[i];
    }
    view_count = unique;
}

static const char *library_title(void)
{
    if (album_filter[0]) return album_filter;
    if (artist_filter[0]) return artist_filter;
    if (genre_filter[0]) return genre_filter;
    static const char *const titles[] = {"Artists", "Albums", "Genres", "Songs"};
    return titles[browse_section];
}



static void release_output(void)
{
    windows_audio(0);
    audio_error = 0;
}

/* Called from plexvideo_update on the shared iFruit player thread. Flush
 * queued Windows audio before video starts. Only undo our own pause. */
__declspec(dllexport) void plexify_video_focus(int active)
{
    if (!online || video_focus == !!active) return;
    video_focus = !!active;
    if (video_focus) release_output();
    px_player_snapshot(&playback);
    if (video_focus) {
        if (!playback.paused && (playback.state == PX_PLAYER_PLAYING ||
                                 playback.state == PX_PLAYER_LOADING)) {
            video_paused_request = playback.request_seq;
            px_player_pause(1);
        }
    } else {
        if (video_paused_request && video_paused_request == playback.request_seq && playback.paused)
            px_player_pause(0);
        video_paused_request = 0;
    }
    px_player_snapshot(&playback);
    dirty = 1;
}

static void stop_music(void)
{
    release_output();
    px_player_stop();
    current = (struct px_track){0};
    history_count = sequence_count = 0;
    ui.cover = NULL;
    art_attempt[0] = 0;
    px_player_snapshot(&playback);
}

static DWORD WINAPI load_catalog(void *unused)
{
    (void)unused;
    wchar_t config[1024];
    char config_path[4096];
    swprintf(config,ARRAYSIZE(config),L"%lsplex.txt",directory);
    /* Older PC music installations used mods\Spotify. Only fall back when
     * the primary file is absent. Never migrate credentials or preferences. */
    static const wchar_t suffix[] = L"\\mods\\Plexify\\";
    size_t len = wcslen(directory), end = ARRAYSIZE(suffix)-1;
    if (len >= end && !_wcsicmp(directory+len-end,suffix) &&
        GetFileAttributesW(config)==INVALID_FILE_ATTRIBUTES && GetLastError()==ERROR_FILE_NOT_FOUND)
        swprintf(config,ARRAYSIZE(config),L"%ls..\\Spotify\\plex.txt",directory);
    if (!WideCharToMultiByte(CP_UTF8,0,config,-1,config_path,sizeof config_path,NULL,NULL)) return 1;
    return !!px_catalog_load(config_path,&sync_job.next,sync_job.error,sizeof sync_job.error);
}

static void start_sync(void)
{
    if (sync_job.thread) return;
    sync_job.error[0] = 0;
    sync_job.thread = CreateThread(NULL,0,load_catalog,NULL,0,NULL);
    snprintf(library_message,sizeof library_message,"%s",sync_job.thread ?
             "Syncing your Plex library…" : "Could not start library sync");
    ui.syncing = !!sync_job.thread;
    dirty = 1;
}

/* Only the phone thread publishes a new catalog. Any existing selection
 * is a copy and a play sequence contains stable Plex keys, never pointers. */
static void publish_catalog(void)
{
    if (!sync_job.thread || WaitForSingleObject(sync_job.thread,0) != WAIT_OBJECT_0) return;
    CloseHandle(sync_job.thread);
    sync_job.thread = NULL;
    ui.syncing = 0;
    if (sync_job.next.server.url[0]) {
        if (strcmp(catalog.server.url,sync_job.next.server.url)) {
            if (catalog.server.url[0]) stop_music();
            queue_count = 0;
            px_catalog_free(&catalog);
            catalog = sync_job.next;
            restore_queue();
            if (catalog.server.playlist[0] || catalog.server.playlist_id[0]) browse_section = SONGS;
        } else {
            px_catalog_free(&catalog);
            catalog = sync_job.next;
        }
        sync_job.next = (struct px_catalog){0};
        snprintf(library_message,sizeof library_message,"%s  ·  %zu tracks",catalog.source,catalog.count);
        update_view();
    } else {
        snprintf(library_message,sizeof library_message,"%s",sync_job.error[0] ?
                 sync_job.error : "Plex sync failed");
    }
    dirty = 1;
}

static DWORD WINAPI load_art(void *unused)
{
    (void)unused;
    return !!px_art_load(&art_job.server,art_job.path,art_job.bytes);
}

static void update_art(void)
{
    if (art_job.thread) {
        if (WaitForSingleObject(art_job.thread,0) != WAIT_OBJECT_0) return;
        DWORD error;
        if (GetExitCodeThread(art_job.thread,&error) && !error &&
            !strcmp(art_job.server.url,catalog.server.url) && !strcmp(current.thumb,art_job.path)) {
            memcpy(cover,art_job.bytes,sizeof cover);
            ui.cover = cover;
            dirty = 1;
        }
        CloseHandle(art_job.thread);
        art_job.thread = NULL;
    }
    if (!current.thumb[0] || !strcmp(current.thumb,art_attempt)) return;
    strcpy(art_attempt,current.thumb);
    strcpy(art_job.path,current.thumb);
    art_job.server = catalog.server;
    art_job.thread = CreateThread(NULL,0,load_art,NULL,0,NULL);
}

static int start_track(const struct px_track *track, int remember, int natural)
{
    if (!track || !online) { notify(track ? "Player unavailable" : "Track unavailable"); return 0; }
    if (!natural) release_output();
    if (px_player_play(&catalog.server,track)) { notify("Could not start playback"); return 0; }
    if (remember && current.key[0] && strcmp(current.key,track->key)) {
        if (history_count == max_history) {
            memmove(history,history+1,(max_history-1)*sizeof *history);
            --history_count;
        }
        strcpy(history[history_count++].text,current.key);
    }
    if (strcmp(current.thumb,track->thumb) || !ui.cover) {
        ui.cover = NULL;
        art_attempt[0] = 0;
    }
    current = *track;
    px_player_snapshot(&playback);
    handled_finish = playback.finished_seq;
    dirty = 1;
    return 1;
}

static void remove_track(size_t pos)
{
    --queue_count;
    memmove(queue+pos,queue+pos+1,(queue_count-pos)*sizeof *queue);
    save(1);
}

static void next_track(int natural)
{
    if (natural && ui.repeat && start_track(find_track(current.key),0,1)) return;
    while (queue_count) {
        const struct px_track *t = find_track(queue[0].text);
        if (t && !start_track(t,1,natural)) return;
        remove_track(0);
        if (t) return;
    }
    while (sequence_position+1 < sequence_count) {
        size_t next = sequence_position+1;
        if (ui.shuffle) {
            random_state = random_state*1664525u+1013904223u;
            size_t pick = next + random_state%(sequence_count-next);
            struct track_key tmp = sequence[next];
            sequence[next] = sequence[pick];
            sequence[pick] = tmp;
        }
        const struct px_track *t = find_track(sequence[next].text);
        if (t && !start_track(t,1,natural)) return;
        sequence_position = next;
        if (t) return;
    }
    if (!natural) notify("End of the play queue");
}

static void previous_track(void)
{
    if (!history_count) { if (current.key[0]) start_track(&current,0,0); return; }
    const struct px_track *t = find_track(history[--history_count].text);
    if (!t) { notify("Previous track unavailable"); return; }
    /* Put the interrupted track back ahead of any manual queue entries. */
    if (current.key[0] && queue_count < max_queue) {
        memmove(queue+1,queue,queue_count*sizeof *queue);
        strcpy(queue[0].text,current.key);
        ++queue_count;
        save(1);
    }
    start_track(t,0,0);
}

static void poll_audio(void)
{
    if (!online || video_focus) return;
    enum px_player_state last = playback.state;
    unsigned before = playback.elapsed_ms;
    px_player_snapshot(&playback);
    if (playback.finished_seq && playback.finished_seq != handled_finish &&
        playback.state == PX_PLAYER_ENDED && playback.request_seq == playback.finished_seq) {
        handled_finish = playback.finished_seq;
        next_track(1);
    }
    static ULONGLONG drain;
    int playing = playback.state == PX_PLAYER_PLAYING;
    if (playing) drain = now + 160;
    /* Leave time for the final queued Windows buffers between songs. */
    int tail = now < drain && (playback.state == PX_PLAYER_ENDED || playback.state == PX_PLAYER_LOADING);
    int error = windows_audio(playing || tail);
    if (last != playback.state || audio_error != error ||
        (page == NOW_PLAYING && before/500 != playback.elapsed_ms/500)) dirty = 1;
    audio_error = error;
}

static const char *play_status(void)
{
    if (owner == INVALID_HANDLE_VALUE) return library_message;
    if (!online) return "Playback worker unavailable";
    if (playback.state == PX_PLAYER_ERROR) return playback.error;
    if (playback.paused) return "Paused";
    if (playback.state == PX_PLAYER_LOADING) return "Buffering from Plex…";
    if (playback.state == PX_PLAYER_ENDED) return "Finished";
    if (!current.key[0]) return library_message;
    if (audio_error) return "Windows audio unavailable";
    return "Playing on Windows";
}

static size_t total(void) { return page == QUEUE ? queue_count : view_count; }
static void change_page(enum page tab)
{
    page = tab;
    note[0] = 0;
    ui.moving = 0;
    grid = 0;
    if (tab == KEYBOARD) strcpy(pending_query,query);
    update_view();
    dirty = 1;
}

static void select_row(int add)
{
    size_t pos = selected[page];
    if (pos >= total()) return;
    if (page == QUEUE) {
        ui.moving = 0;
        if (add) remove_track(pos);
        else if (start_track(find_track(queue[pos].text),1,0)) {
            remove_track(pos);
            change_page(NOW_PLAYING);
        }
        if (selected[QUEUE] && (size_t)selected[QUEUE] >= queue_count) --selected[QUEUE];
        return;
    }
    const struct px_track *t = &catalog.tracks[view[pos]];
    if (view_kind != SONGS) {
        if (view_kind == ARTISTS) strcpy(artist_filter,label_for(ARTISTS,t));
        else if (view_kind == GENRES) strcpy(genre_filter,label_for(GENRES,t));
        else {
            strcpy(album_filter,label_for(ALBUMS,t));
            strcpy(album_artist,t->artist);
        }
        selected[LIBRARY] = 0;
        letter_filter = 0;
        update_view();
    } else if (add) {
        if (queue_count >= max_queue) { notify("Queue is full"); return; }
        strcpy(queue[queue_count++].text,t->key);
        save(1);
        notify("Added to queue");
    } else if (start_track(t,1,0)) {
        free(sequence);
        sequence = malloc(view_count * sizeof *sequence);
        sequence_count = sequence ? view_count : 0;
        sequence_position = pos;
        for (size_t i=0; i<sequence_count; ++i)
            strcpy(sequence[i].text,catalog.tracks[view[i]].key);
        change_page(NOW_PLAYING);
        selected[NOW_PLAYING] = TOGGLE;
    }
}

static void adjust(int setting, int step)
{
    switch (setting) {
    case STYLE: ui.style = (ui.style+MENU_STYLES+step)%MENU_STYLES; break;
    case APP_ICON: ui.icon_choice = (ui.icon_choice+ICON_CHOICES+step)%ICON_CHOICES; break;
    case LEVEL:
        ui.volume = max(0,min(100,ui.volume+step*5));
        px_player_volume(ui.volume);
        break;
    case SYNC: start_sync(); return;
    case STOP: stop_music(); notify("Playback stopped"); return;
    }
    save(0);
}

static void play_pause(void)
{
    if (playback.state == PX_PLAYER_PLAYING || playback.state == PX_PLAYER_PAUSED ||
        playback.state == PX_PLAYER_LOADING) {
        px_player_pause(!playback.paused);
    } else if (current.key[0]) start_track(&current,0,0);
    else if (queue_count) next_track(0);
    else if (catalog.count) change_page(LIBRARY);
    else start_sync();
}

static void keyboard_input(char ch)
{
    if (page == LETTERS) {
        if (ch == 0 || (ch >= 'A' && ch <= 'Z')) {
            letter_filter = ch;
            selected[LIBRARY] = 0;
            change_page(LIBRARY);
        }
    } else if (page == KEYBOARD) {
        size_t n = strlen(pending_query);
        if (ch == '\n') {
            strcpy(query,pending_query);
            selected[SEARCH] = 0;
            change_page(SEARCH);
        } else if (!ch) pending_query[0] = 0;
        else if (ch == '\b') { if (n) pending_query[n-1] = 0; }
        else if (n+1 < sizeof pending_query) {
            pending_query[n] = ch;
            pending_query[n+1] = 0;
        }
    }
    dirty = 1;
}

static int nested(void) { return artist_filter[0] || genre_filter[0] || album_filter[0]; }

static int navigate(enum command cmd)
{
    dirty = 1;
    if (cmd == CANCEL) return -1;
    if (owner == INVALID_HANDLE_VALUE) return cmd == BACK ? -1 : 0;
    if (cmd == BACK) {
        if (page == KEYBOARD) change_page(SEARCH);
        else if (page == LETTERS) change_page(LIBRARY);
        else if (page == LIBRARY && (nested() || letter_filter)) {
            if (letter_filter) letter_filter = 0;
            else if (album_filter[0]) album_filter[0] = album_artist[0] = 0;
            else artist_filter[0] = genre_filter[0] = 0;
            selected[LIBRARY] = 0;
            update_view();
        } else if (ui.moving) ui.moving = 0;
        else if (page != NOW_PLAYING) change_page(NOW_PLAYING);
        else return -1;
        return 0;
    }
    if (page == KEYBOARD || page == LETTERS) {
        int cells = page == KEYBOARD ? 42 : 28;
        if (cmd == LEFT || cmd == RIGHT || cmd == UP || cmd == DOWN) {
            int step = cmd == UP ? -GRID_COLS : cmd == DOWN ? GRID_COLS : cmd == LEFT ? -1 : 1;
            grid = (grid+cells+step)%cells;
        } else if (cmd == ACCEPT) {
            if (page == LETTERS) {
                if (grid < 27) keyboard_input(grid == 26 ? 0 : 'A'+grid);
                else change_page(LIBRARY);
            } else keyboard_input("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .-\b\0\n"[grid]);
        } else if (cmd == ACTION || cmd == ERASE) keyboard_input(page == LETTERS ? 0 : '\b');
        else if (cmd == EXTRA || cmd == GO) keyboard_input('\n');
        else if (cmd == TYPE_SPACE) keyboard_input(' ');
        return 0;
    }
    int *pos = &selected[page];
    int step = cmd == LEFT || cmd == UP || cmd == PREV_PAGE ? -1 : 1;
    switch (cmd) {
    case NEXT_TAB: case PREV_TAB:
        change_page((page+TABS+(cmd==NEXT_TAB ? 1 : -1))%TABS); return 0;
    case SKIP_BACK: previous_track(); return 0;
    case SKIP_NEXT: next_track(0); return 0;
    case PAUSE_SONG: play_pause(); return 0;
    case RELOAD: start_sync(); return 0;
    case VOLUME_UP: case VOLUME_DOWN: adjust(LEVEL,cmd == VOLUME_UP ? 1 : -1); return 0;
    case PICK_STYLE: adjust(STYLE,1); return 0;
    default: break;
    }
    if (page == NOW_PLAYING) {
        if (cmd == LEFT || cmd == RIGHT) *pos = (*pos+BUTTONS+step)%BUTTONS;
        if (cmd == UP || cmd == DOWN) adjust(LEVEL,-step);
        if (cmd == ACCEPT) {
            switch (*pos) {
            case SHUFFLE: ui.shuffle = !ui.shuffle; save(0); break;
            case PREV: previous_track(); break;
            case TOGGLE: play_pause(); break;
            case NEXT: next_track(0); break;
            case REPEAT: ui.repeat = !ui.repeat; save(0); break;
            }
        }
        if (cmd == ACTION) change_page(LIBRARY);
        if (cmd == EXTRA) change_page(SETTINGS);
    } else if (page == SETTINGS) {
        if (cmd == UP || cmd == DOWN) *pos = (*pos+SETTINGS_COUNT+step)%SETTINGS_COUNT;
        if (cmd == ACCEPT || ((cmd == LEFT || cmd == RIGHT) && *pos <= LEVEL)) adjust(*pos,step);
    } else if (cmd == UP || cmd == DOWN || cmd == PREV_PAGE || cmd == NEXT_PAGE ||
               (page != LIBRARY && (cmd == LEFT || cmd == RIGHT))) {
        int one = cmd == UP || cmd == DOWN;
        int count = (int)total();
        if (count == 0) return 0;
        int to = max(0,min(count-1,*pos+step*(one ? 1 : ROWS)));
        if (page == QUEUE && ui.moving && to != *pos && *pos < count) {
            struct track_key entry = queue[*pos];
            memmove(queue+min(*pos,to)+(to<*pos),queue+min(*pos,to)+(to>*pos),
                    abs(to-*pos)*sizeof entry);
            queue[to] = entry;
            save(1);
        }
        *pos = to;
    } else if (page == LIBRARY && (cmd == LEFT || cmd == RIGHT)) {
        browse_section = (browse_section+4+step)%4;
        artist_filter[0] = genre_filter[0] = album_filter[0] = album_artist[0] = letter_filter = 0;
        selected[LIBRARY] = 0;
        update_view();
    } else if (cmd == EXTRA) {
        if (page == LIBRARY) change_page(LETTERS);
        else if (page == SEARCH) change_page(KEYBOARD);
        else if (queue_count) ui.moving = !ui.moving;
    } else if (cmd == ACCEPT || cmd == ACTION) {
        if (page == SEARCH && !view_count) change_page(KEYBOARD);
        else if (page == QUEUE && ui.moving && cmd == ACCEPT) ui.moving = 0;
        else select_row(cmd == ACTION);
    }
    return 0;
}

static const uint8_t *draw(void)
{
    int list = page == LIBRARY || page == SEARCH || page == QUEUE;
    ui.page = page;
    ui.heading = page == LIBRARY ? library_title() : page == QUEUE ? "Up Next" :
                 page == SEARCH || page == KEYBOARD ? "Search" :
                 page == LETTERS ? "Jump to letter" : page == SETTINGS ? "Settings" : "Now Playing";
    ui.query = page == KEYBOARD ? pending_query : query;
    ui.message = note[0] ? note : library_message;
    ui.status = note[0] ? note : play_status();
    ui.queued = queue_count;
    ui.letter = letter_filter;
    ui.nested = nested();
    ui.section = browse_section;
    ui.kind = page == QUEUE ? SONGS : view_kind;
    ui.total = catalog.count;
    if (list) {
        ui.total = total();
        if ((size_t)selected[page] >= ui.total) selected[page] = ui.total ? (int)ui.total-1 : 0;
        ui.first = selected[page]/ROWS*ROWS;
        for (size_t i=0; i<ROWS && i+ui.first<ui.total; ++i) {
            size_t row = i+ui.first;
            const struct px_track *t = page == QUEUE ? find_track(queue[row].text) : &catalog.tracks[view[row]];
            if (!t) { ui.rows[i] = (struct row){"Unavailable","Track missing from library",0,0}; continue; }
            ui.rows[i] = (struct row){ label_for(ui.kind,t),
                ui.kind == ARTISTS ? "Artist" : ui.kind == GENRES ? "Genre" : t->artist,
                ui.kind == SONGS ? t->duration_ms : 0,
                ui.kind == SONGS && !strcmp(current.key,t->key) };
        }
    }
    ui.cursor = page < TABS ? selected[page] : grid;
    return view_draw(&ui);
}

static unsigned previous;
static uint64_t typed;
static int armed;
static ULONGLONG repeat_at, scan_at;
#define KEY(k) (1u << (k))

static int controls(void)
{
    static const struct { int vk; enum command cmd; } keys[] = {
        {VK_UP,UP},{VK_DOWN,DOWN},{VK_LEFT,LEFT},{VK_RIGHT,RIGHT},
        {VK_ESCAPE,CANCEL},{VK_PRIOR,PREV_PAGE},{VK_NEXT,NEXT_PAGE},
        {VK_OEM_PLUS,VOLUME_UP},{VK_OEM_MINUS,VOLUME_DOWN},
        {VK_OEM_4,SKIP_BACK},{VK_OEM_6,SKIP_NEXT},{VK_F5,RELOAD}
    };
    unsigned held = 0, pad = 0;
    uint64_t letters = 0;
    int edit = page == KEYBOARD || page == LETTERS;
    for (size_t i=0;i<ARRAYSIZE(keys);++i)
        if (GetAsyncKeyState(keys[i].vk)<0) held |= KEY(keys[i].cmd);
    if (GetAsyncKeyState(VK_RETURN)<0) held |= KEY(page == KEYBOARD ? GO : ACCEPT);
    if (GetAsyncKeyState(VK_BACK)<0) held |= KEY(page == KEYBOARD ? ERASE : BACK);
    if (GetAsyncKeyState(VK_SPACE)<0) held |= KEY(edit ? TYPE_SPACE : PAUSE_SONG);
    if (GetAsyncKeyState(VK_TAB)<0) held |= KEY(GetAsyncKeyState(VK_SHIFT)<0 ? PREV_TAB : NEXT_TAB);
    static const char alphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    /* Poll letters only for an active on-screen keyboard. */
    if (edit) {
        for (int i=0;i<36;++i) if (GetAsyncKeyState(alphabet[i])<0) letters |= UINT64_C(1)<<i;
    } else {
        if (GetAsyncKeyState('X')<0) held |= KEY(ACTION);
        if (GetAsyncKeyState('Y')<0) held |= KEY(EXTRA);
        if (GetAsyncKeyState('T')<0) held |= KEY(PICK_STYLE);
        if (GetAsyncKeyState('R')<0) held |= KEY(RELOAD);
    }
    XINPUT_STATE state;
    for (DWORD slot=0;slot<XUSER_MAX_COUNT;++slot) {
        if (XInputGetState(slot,&state)) continue;
        WORD b = state.Gamepad.wButtons;
        if (b & XINPUT_GAMEPAD_DPAD_UP) pad |= KEY(UP);
        if (b & XINPUT_GAMEPAD_DPAD_DOWN) pad |= KEY(DOWN);
        if (b & XINPUT_GAMEPAD_DPAD_LEFT) pad |= KEY(LEFT);
        if (b & XINPUT_GAMEPAD_DPAD_RIGHT) pad |= KEY(RIGHT);
        if (b & XINPUT_GAMEPAD_A) pad |= KEY(ACCEPT);
        if (b & XINPUT_GAMEPAD_B) pad |= KEY(BACK);
        if (b & XINPUT_GAMEPAD_X) pad |= KEY(ACTION);
        if (b & XINPUT_GAMEPAD_Y) pad |= KEY(EXTRA);
        if (b & XINPUT_GAMEPAD_LEFT_SHOULDER) pad |= KEY(PREV_TAB);
        if (b & XINPUT_GAMEPAD_RIGHT_SHOULDER) pad |= KEY(NEXT_TAB);
        if (b & XINPUT_GAMEPAD_START) pad |= KEY(edit ? GO : PAUSE_SONG);
        /* Only the standalone player uses trigger shortcuts. In a car an
         * already held accelerator must neither skip a track nor block A. */
        if (ui.desktop && state.Gamepad.bLeftTrigger > 140) pad |= KEY(page == NOW_PLAYING ? SKIP_BACK : PREV_PAGE);
        if (ui.desktop && state.Gamepad.bRightTrigger > 140) pad |= KEY(page == NOW_PLAYING ? SKIP_NEXT : NEXT_PAGE);
    }
    if (!ui.desktop && now >= scan_at) {
        quiet_pad(PAD_STICKS,0);
        scan_at = now+250;
    }
    if (!armed) { armed = !(held || pad || letters); return 0; }
    if ((held || pad || letters) && ui.pad != !!pad) { ui.pad = !!pad; dirty = 1; }
    held |= pad;
    unsigned pressed = held & ~previous;
    previous = held;
    unsigned arrows = held & (KEY(UP)|KEY(DOWN)|KEY(LEFT)|KEY(RIGHT)|KEY(ERASE));
    if (pressed & arrows) repeat_at = now+360;
    else if (arrows && now >= repeat_at) { pressed |= arrows; repeat_at = now+90; }
    for (int i=0;i<36;++i) if ((letters & ~typed) & (UINT64_C(1)<<i)) keyboard_input(alphabet[i]);
    typed = letters;
    for (int i=0;i<=PICK_STYLE;++i) if (pressed & KEY(i)) {
        enum page old = page;
        if (navigate(i)<0) return -1;
        if (page != old) { previous = 0; typed = 0; armed = 0; break; }
    }
    return 0;
}

__declspec(dllexport) void plexify_desktop(void) { ui.desktop = 1; }

/* Desktop clicks arrive in logical phone coordinates on the UI thread.
 * Reuse the same navigation actions and selection rules as the controller. */
__declspec(dllexport) void plexify_pointer(int x, int y, int action)
{
    if (!ui.desktop || !initialized || !visible || owner == INVALID_HANDLE_VALUE) return;
    dirty = 1;
    ui.pad = 0;
    if (action == 1) { navigate(BACK); return; }
    if (action == 2 || action == 3) { navigate(action == 2 ? UP : DOWN); return; }
    if (y >= 679 && y < 754 && x >= 21 && x < 411) {
        change_page((x-21)/78);
    } else if (page == NOW_PLAYING) {
        if (y >= 514 && y <= 579 && x >= 34 && x < 399) {
            selected[page] = (x-34)/73;
            navigate(ACCEPT);
        } else if (y >= 583 && y < 620 && x >= 73 && x < 335) {
            ui.volume = min(100,max(0,(x-79+6)*20/249*5));
            px_player_volume(ui.volume);
            save(0);
        } else if (y >= 117 && y < 374 && x >= 88 && x < 344) play_pause();
        else if (y >= 622 && y < 665 && x < 263) change_page(x < 140 ? LIBRARY : SETTINGS);
    } else if (page == SETTINGS) {
        int offset = y - SETTING_TOP;
        if (offset >= 0 && offset < SETTINGS_COUNT * SETTING_STRIDE &&
            offset % SETTING_STRIDE < SETTING_HEIGHT && x >= 17 && x < 415) {
            selected[page] = offset / SETTING_STRIDE;
            if (selected[page] == LEVEL) adjust(LEVEL,x<260 ? -1 : 1);
            else navigate(ACCEPT);
        } else if (selected[SETTINGS] == STYLE && y >= 459 && y < 545 && x >= 29 && x < 397) {
            ui.style = (x-29)/46;
            save(0);
        } else if (selected[SETTINGS] == APP_ICON && y >= ICON_TOP && y < ICON_TOP+ICON_STRIDE &&
                   x >= ICON_LEFT && x < ICON_LEFT + ICON_STRIDE*ICON_CHOICES) {
            ui.icon_choice = (x-ICON_LEFT)/ICON_STRIDE;
            save(0);
        }
    } else if (page == LETTERS || page == KEYBOARD) {
        if (x >= 18 && x < 417 && y >= 207 && y < (page == LETTERS ? 459 : 585)) {
            grid = (y-207)/63*GRID_COLS + (x-18)/57;
            navigate(ACCEPT);
        }
    } else if (x >= 17 && x < 415) {
        if (y >= 114 && y < 163) {
            if (page == LIBRARY) {
                browse_section = min(3,max(0,(x-21)/97));
                artist_filter[0] = album_filter[0] = album_artist[0] = genre_filter[0] = letter_filter = 0;
                selected[page] = 0;
                update_view();
            } else navigate(EXTRA);
        } else if (page == SEARCH && !view_count && y >= 220 && y < 465) change_page(KEYBOARD);
        else if (y >= 174 && y < 558) {
            size_t pos = ui.first + (y-174)/64;
            if (pos < total()) {
                selected[page] = (int)pos;
                navigate(GetAsyncKeyState(VK_SHIFT)<0 ? ACTION : ACCEPT);
            }
        }
    }
}

/* Both kinds of visible frame keep controller focus. The shared phone host
 * uses the second result to refresh only this app's saved icon and splash. */
enum { FRAME_PAD_LOCKED = 2, FRAME_PAD_LOCKED_STYLE_CHANGED = 4 };

__declspec(dllexport) int plexify_update_v2(int show, const uint8_t **frame)
{
    now = GetTickCount64();
    if (!initialized) {
        if (!show || !frame) return 0;
        if (!view_init()) return -1;
        initialized = 1;
        random_state = (unsigned)now;
    }
    if (show && !visible && (!owner || owner == INVALID_HANDLE_VALUE)) {
        if (app_paths()) {
            online = px_player_init()==0;
            preferences();
            start_sync();
        } else {
            owner = INVALID_HANDLE_VALUE;
            snprintf(library_message,sizeof library_message,"Close the other player or use a writable folder.");
        }
    }
    if (owner && owner != INVALID_HANDLE_VALUE) {
        publish_catalog();
        poll_audio();
        update_art();
    }
    if (note[0] && now >= note_until) { note[0] = 0; dirty = 1; }
    if (!show || !frame) {
        if (visible && !ui.desktop) quiet_pad(PAD_NORMAL,0);
        visible = 0;
        return 0;
    }
    if (!visible) {
        visible = dirty = 1;
        armed = previous = 0;
        typed = scan_at = 0;
    }
    enum menu_style initial_style = ui.style;
    int initial_icon = ui.icon_choice;
    if (controls()<0) {
        if (!ui.desktop) quiet_pad(PAD_NORMAL,0);
        visible = 0;
        return -1;
    }
    if (!dirty) return 0;
    dirty = 0;
    *frame = draw();
    return ui.style != initial_style || ui.icon_choice != initial_icon
        ? FRAME_PAD_LOCKED_STYLE_CHANGED : FRAME_PAD_LOCKED;
}

/* Existing phone hosts recognize only 2 as a locked frame. */
__declspec(dllexport) int plexify_update(int show, const uint8_t **frame)
{
    int result = plexify_update_v2(show, frame);
    return result == FRAME_PAD_LOCKED_STYLE_CHANGED ? FRAME_PAD_LOCKED : result;
}

__declspec(dllexport) void plexify_shutdown(void)
{
    if (!initialized) return;
    if (!ui.desktop) quiet_pad(PAD_NORMAL,0);
    release_output();
    if (online) px_player_shutdown();
    if (sync_job.thread) { WaitForSingleObject(sync_job.thread,INFINITE); CloseHandle(sync_job.thread); }
    if (art_job.thread) { WaitForSingleObject(art_job.thread,INFINITE); CloseHandle(art_job.thread); }
    px_catalog_free(&sync_job.next);
    px_catalog_free(&catalog);
    free(view);
    free(sequence);
    view_destroy();
    if (owner && owner != INVALID_HANDLE_VALUE) CloseHandle(owner);
}
