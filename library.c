#include "library.h"

#include <ctype.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#endif

enum { PAGE_ROWS = 200, MAX_ROWS = 120000, MAX_SECTIONS = 1024, JSON_LIMIT = 12 * 1024 * 1024 };

static int fail(char *error, size_t cap, const char *reason) {
    if (error && cap) snprintf(error, cap, "%s", reason);
    return -1;
}

static int prefix(const char *text, const char *start) {
    return strncmp(text, start, strlen(start)) == 0;
}

static int hex(unsigned char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

int px_path_valid(const char *path) {
    if (!path || path[0] != '/' || path[1] == '/') return 0;
    for (const unsigned char *p = (const unsigned char *)path; *p; ++p) {
        if (*p == '%') {
            if (!p[1] || !p[2]) return 0;
            int a = hex(p[1]);
            int b = hex(p[2]);
            if (a < 0 || b < 0) return 0;
            int c = 16 * a + b;
            if (c < 32 || c == 127 || c == '/' || c == '\\') return 0;
            p += 2;
        } else if (*p >= 127 || (!isalnum(*p) && !strchr("/._~-!$&'()*+,;=:@?", *p))) {
            return 0;
        }
    }
    return 1;
}

static int digits(const char *s) {
    if (!*s) return 0;
    for (; *s; ++s) if (*s < '0' || *s > '9') return 0;
    return 1;
}

static char *trim(char *s) {
    while (isspace((unsigned char)*s)) ++s;
    size_t n = strlen(s);
    while (n && isspace((unsigned char)s[n - 1])) s[--n] = 0;
    return s;
}

static int set_string(char *out, size_t cap, const char *value) {
    size_t len = strlen(value);
    if (len >= cap) return -1;
    memcpy(out, value, len + 1);
    return 0;
}

static int same_name(const char *a, const char *b) {
    while (*a && *b && tolower((unsigned char)*a) == tolower((unsigned char)*b)) {
        ++a;
        ++b;
    }
    return *a == 0 && *b == 0;
}

static int valid_origin(char *url) {
    size_t len = strlen(url);
    while (len && url[len - 1] == '/') url[--len] = 0;
    const char *start = prefix(url, "http://") ? url + 7 : prefix(url, "https://") ? url + 8 : NULL;
    if (!start || !*start) return 0;
    const char *p = start;
    if (*p == '[') {
        const char *address = ++p;
        while (*p && *p != ']') {
            if (hex((unsigned char)*p) < 0 && *p != ':' && *p != '.') return 0;
            ++p;
        }
        if (*p != ']' || p == address || !memchr(address, ':', (size_t)(p - address))) return 0;
        ++p;
    } else {
        while (*p && *p != ':') {
            unsigned char c = (unsigned char)*p;
            if (c >= 127 || (!isalnum(c) && c != '-' && c != '.')) return 0;
            ++p;
        }
        if (p == start || *start == '.') return 0;
    }
    if (!*p) return 1;
    if (*p++ != ':' || !digits(p)) return 0;
    unsigned port = 0;
    for (; *p; ++p) {
        port = port * 10u + (unsigned)(*p - '0');
        if (port > 65535u) return 0;
    }
    return port > 0;
}

static FILE *open_config(const char *file) {
#ifdef _WIN32
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, file, -1, NULL, 0);
    if (n <= 0) return NULL;
    wchar_t *wide = malloc((size_t)n * sizeof *wide);
    if (!wide) return NULL;
    FILE *f = NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, file, -1, wide, n))
        f = _wfopen(wide, L"rb");
    free(wide);
    return f;
#else
    return fopen(file, "rb");
#endif
}

static int server_read(const char *file, struct px_server *server, char *error, size_t cap) {
    char config[16385];
    FILE *f = open_config(file);
    if (!f) return fail(error, cap, "Add mods/Plexify/plex.txt with your Plex URL and token.");
    size_t count = fread(config, 1, sizeof config, f);
    int readable = count < sizeof config && !ferror(f);
    fclose(f);
    if (!readable || memchr(config, 0, count)) return fail(error, cap, "Plex settings could not be read.");
    config[count] = 0;
    char *line = config;
    if (count >= 3 && memcmp(line, "\xef\xbb\xbf", 3) == 0) line += 3;
    while (*line) {
        char *next = strchr(line, '\n');
        if (next) *next++ = 0;
        char *key = trim(line);
        char *val = strchr(key, '=');
        if (*key != '#' && *key != ';' && val) {
            *val++ = 0;
            val = trim(val);
            key = trim(key);
            int bad = 0;
            if (strcmp(key, "url") == 0) bad = set_string(server->url, sizeof server->url, val);
            else if (strcmp(key, "token") == 0) bad = set_string(server->token, sizeof server->token, val);
            else if (strcmp(key, "section_id") == 0) bad = set_string(server->section_id, sizeof server->section_id, val);
            else if (strcmp(key, "library") == 0 || strcmp(key, "section") == 0)
                bad = set_string(server->library, sizeof server->library, val);
            else if (strcmp(key, "playlist") == 0) bad = set_string(server->playlist, sizeof server->playlist, val);
            else if (strcmp(key, "playlist_id") == 0) bad = set_string(server->playlist_id, sizeof server->playlist_id, val);
            else if (strcmp(key, "limit") == 0 && *val) {
                char *end;
                unsigned long n = strtoul(val, &end, 10);
                if (!digits(val) || *end || n > MAX_ROWS) bad = 1;
                else server->limit = n;
            }
            if (bad) return fail(error, cap, "A Plex setting is too long or invalid.");
        }
        if (!next) break;
        line = next;
    }
    if (!valid_origin(server->url)) return fail(error, cap, "Set url to a Plex server such as http://192.168.1.5:32400.");
    if (!server->token[0]) return fail(error, cap, "Add your Plex token to plex.txt.");
    for (const unsigned char *p = (const unsigned char *)server->token; *p; ++p)
        if (*p < 33 || *p > 126) return fail(error, cap, "The Plex token has an invalid character.");
    if (server->section_id[0] && !digits(server->section_id)) {
        if (!server->library[0]) set_string(server->library, sizeof server->library, server->section_id);
        server->section_id[0] = 0;
    }
    if (server->playlist_id[0] && !digits(server->playlist_id))
        return fail(error, cap, "playlist_id must be a numeric Plex playlist ID.");
    return 0;
}

/* Lightweight token tree. `next` skips the entire subtree and keeps iteration bounded. */
enum kind { J_STRING, J_NUMBER, J_ARRAY, J_OBJECT, J_LITERAL };
#define J_NONE UINT32_MAX
struct token {
    uint32_t first, end, next;
    enum kind kind;
};
struct document {
    unsigned char *bytes;
    size_t size, pos;
    struct token *tokens;
    uint32_t count, capacity;
};

static void skip_space(struct document *d) {
    while (d->pos < d->size && strchr(" \r\n\t", d->bytes[d->pos]) && d->bytes[d->pos]) ++d->pos;
}

static int take(struct document *d, unsigned char c) {
    if (d->pos >= d->size || d->bytes[d->pos] != c) return 0;
    ++d->pos;
    return 1;
}

static int scan_string(struct document *d) {
    while (d->pos < d->size) {
        unsigned char c = d->bytes[d->pos++];
        if (c == '"') return 0;
        if (c < 32) return -1;
        if (c != '\\') continue;
        if (d->pos >= d->size) return -1;
        c = d->bytes[d->pos++];
        if (c == 'u') {
            if (d->size - d->pos < 4) return -1;
            for (size_t i = 0; i < 4; ++i) if (hex(d->bytes[d->pos++]) < 0) return -1;
        } else if (!c || !strchr("\"\\/bfnrt", c)) return -1;
    }
    return -1;
}

static int digit_here(struct document *d) {
    return d->pos < d->size && d->bytes[d->pos] >= '0' && d->bytes[d->pos] <= '9';
}

static int number(struct document *d) {
    take(d, '-');
    if (!digit_here(d)) return -1;
    if (!take(d, '0')) while (digit_here(d)) ++d->pos;
    if (take(d, '.')) {
        if (!digit_here(d)) return -1;
        while (digit_here(d)) ++d->pos;
    }
    if (take(d, 'e') || take(d, 'E')) {
        if (!take(d, '+')) take(d, '-');
        if (!digit_here(d)) return -1;
        while (digit_here(d)) ++d->pos;
    }
    return 0;
}

static int scan(struct document *d, unsigned depth) {
    skip_space(d);
    if (d->pos >= d->size || depth >= 64) return -1;
    if (d->count == d->capacity) {
        uint32_t next = d->capacity ? 2 * d->capacity : 1024;
        if (next > 524288) return -1;
        struct token *grown = realloc(d->tokens, next * sizeof *grown);
        if (!grown) return -1;
        d->tokens = grown;
        d->capacity = next;
    }
    uint32_t i = d->count++;
    uint32_t first = (uint32_t)d->pos;
    enum kind kind;
    if (take(d, '"')) {
        kind = J_STRING;
        if (scan_string(d)) return -1;
    } else if (take(d, '[') || take(d, '{')) {
        int object = d->bytes[first] == '{';
        unsigned char end = object ? '}' : ']';
        kind = object ? J_OBJECT : J_ARRAY;
        skip_space(d);
        if (!take(d, end)) {
            for (;;) {
                if (object) {
                    if (d->pos >= d->size || d->bytes[d->pos] != '"' || scan(d, depth + 1)) return -1;
                    skip_space(d);
                    if (!take(d, ':')) return -1;
                }
                if (scan(d, depth + 1)) return -1;
                skip_space(d);
                if (take(d, end)) break;
                if (!take(d, ',')) return -1;
                skip_space(d);
            }
        }
    } else if (digit_here(d) || d->bytes[d->pos] == '-') {
        kind = J_NUMBER;
        if (number(d)) return -1;
    } else {
        kind = J_LITERAL;
        const char *word = d->bytes[d->pos] == 't' ? "true" : d->bytes[d->pos] == 'f' ? "false" : "null";
        size_t len = strlen(word);
        if (d->size - d->pos < len || memcmp(d->bytes + d->pos, word, len)) return -1;
        d->pos += len;
    }
    d->tokens[i] = (struct token){first, (uint32_t)d->pos, d->count, kind};
    return 0;
}

static void document_free(struct document *d) {
    free(d->tokens);
    free(d->bytes);
    memset(d, 0, sizeof *d);
}

static int document_get(const struct px_server *server, const char *path, struct document *d,
                        char *error, size_t cap) {
    if (!px_path_valid(path)) return fail(error, cap, "Invalid Plex request path.");
    if (px_http_get(server, path, &d->bytes, &d->size, JSON_LIMIT, error, cap)) {
        document_free(d);
        return -1;
    }
    if (d->size >= 3 && memcmp(d->bytes, "\xef\xbb\xbf", 3) == 0) d->pos = 3;
    if (d->size <= JSON_LIMIT && scan(d, 0) == 0) {
        skip_space(d);
        if (d->pos == d->size && d->tokens[0].kind == J_OBJECT) return 0;
    }
    document_free(d);
    return fail(error, cap, "Plex did not return valid library data.");
}

static int is(const struct document *d, uint32_t i, enum kind k) {
    return i < d->count && d->tokens[i].kind == k;
}

static int word(const struct document *d, uint32_t i, const char *text) {
    if (!is(d, i, J_STRING)) return 0;
    struct token t = d->tokens[i];
    size_t len = t.end - t.first - 2;
    return strlen(text) == len && memcmp(d->bytes + t.first + 1, text, len) == 0;
}

static uint32_t field(const struct document *d, uint32_t object, const char *key) {
    if (!is(d, object, J_OBJECT)) return J_NONE;
    for (uint32_t i = object + 1; i < d->tokens[object].next; i = d->tokens[i + 1].next)
        if (word(d, i, key)) return i + 1;
    return J_NONE;
}

static uint32_t first_object(const struct document *d, uint32_t array) {
    if (!is(d, array, J_ARRAY)) return J_NONE;
    for (uint32_t i = array + 1; i < d->tokens[array].next; i = d->tokens[i].next)
        if (is(d, i, J_OBJECT)) return i;
    return J_NONE;
}

static unsigned unicode_word(const unsigned char *p) {
    return (unsigned)(hex(p[0]) * 4096 + hex(p[1]) * 256 + hex(p[2]) * 16 + hex(p[3]));
}

static size_t emit_utf8(unsigned n, unsigned char out[4]) {
    if (n < 128) {
        out[0] = (unsigned char)n;
        return 1;
    }
    if (n < 2048) {
        out[0] = (unsigned char)(0xc0 | (n >> 6));
        out[1] = (unsigned char)(0x80 | (n & 63));
        return 2;
    }
    if (n < 65536) {
        out[0] = (unsigned char)(0xe0 | (n >> 12));
        out[1] = (unsigned char)(0x80 | ((n >> 6) & 63));
        out[2] = (unsigned char)(0x80 | (n & 63));
        return 3;
    }
    out[0] = (unsigned char)(0xf0 | (n >> 18));
    out[1] = (unsigned char)(0x80 | ((n >> 12) & 63));
    out[2] = (unsigned char)(0x80 | ((n >> 6) & 63));
    out[3] = (unsigned char)(0x80 | (n & 63));
    return 4;
}

static size_t utf8_width(const unsigned char *p, const unsigned char *end) {
    unsigned char c = *p;
    size_t n = c < 0x80 ? 1 : c >= 0xc2 && c <= 0xdf ? 2 :
               c >= 0xe0 && c <= 0xef ? 3 : c >= 0xf0 && c <= 0xf4 ? 4 : 0;
    if (!n || (size_t)(end - p) < n) return 0;
    if (n == 3 && ((c == 0xe0 && p[1] < 0xa0) || (c == 0xed && p[1] >= 0xa0))) return 0;
    if (n == 4 && ((c == 0xf0 && p[1] < 0x90) || (c == 0xf4 && p[1] >= 0x90))) return 0;
    for (size_t i = 1; i < n; ++i) if ((p[i] & 0xc0) != 0x80) return 0;
    return n;
}

static int string(const struct document *d, uint32_t i, char *out, size_t cap, int truncate) {
    if (!cap) return 0;
    out[0] = 0;
    if (!is(d, i, J_STRING)) return 0;
    const unsigned char *p = d->bytes + d->tokens[i].first + 1;
    const unsigned char *end = d->bytes + d->tokens[i].end - 1;
    size_t used = 0;
    while (p < end) {
        unsigned char buf[4];
        const unsigned char *bytes = p;
        size_t n;
        if (*p == '\\') {
            unsigned ch = p[1];
            p += 2;
            if (ch == 'u') {
                ch = unicode_word(p);
                p += 4;
                if (ch >= 0xd800 && ch <= 0xdbff && end - p >= 6 && p[0] == '\\' && p[1] == 'u') {
                    unsigned low = unicode_word(p + 2);
                    if (low >= 0xdc00 && low <= 0xdfff) {
                        ch = 0x10000 + ((ch - 0xd800) << 10) + (low - 0xdc00);
                        p += 6;
                    }
                }
                if (ch >= 0xd800 && ch <= 0xdfff) ch = 0xfffd;
            } else if (strchr("bfnrt", (int)ch)) ch = ' ';
            n = emit_utf8(ch < 32 || ch == 127 ? ' ' : ch, buf);
            bytes = buf;
        } else {
            n = utf8_width(p, end);
            if (!n) {
                ++p;
                n = emit_utf8(0xfffd, buf);
                bytes = buf;
            } else p += n;
        }
        if (n >= cap - used) {
            if (truncate) break;
            out[0] = 0;
            return 0;
        }
        memcpy(out + used, bytes, n);
        used += n;
    }
    out[used] = 0;
    return 1;
}

static int numeric_text(const struct document *d, uint32_t i, char *out, size_t cap) {
    if (is(d, i, J_STRING)) return string(d, i, out, cap, 0) && digits(out);
    if (!is(d, i, J_NUMBER)) return 0;
    size_t n = d->tokens[i].end - d->tokens[i].first;
    if (n >= cap) return 0;
    memcpy(out, d->bytes + d->tokens[i].first, n);
    out[n] = 0;
    return digits(out);
}

static int unsigned_field(const struct document *d, uint32_t i, unsigned *out) {
    char text[24];
    if (!numeric_text(d, i, text, sizeof text)) return 0;
    unsigned n = 0;
    for (const char *p = text; *p; ++p) {
        unsigned digit = (unsigned)(*p - '0');
        if (n > (UINT_MAX - digit) / 10) return 0;
        n = n * 10 + digit;
    }
    *out = n;
    return 1;
}

static int media_key(const char *path, const char *start) {
    return prefix(path, start) && path[strlen(start)] && !strchr(path, '?') && px_path_valid(path);
}

static int part_key(const struct document *d, uint32_t row, char *out, size_t cap) {
    uint32_t media = field(d, row, "Media");
    if (!is(d, media, J_ARRAY)) return 0;
    for (uint32_t m = media + 1; m < d->tokens[media].next; m = d->tokens[m].next) {
        uint32_t parts = field(d, m, "Part");
        if (!is(d, parts, J_ARRAY)) continue;
        for (uint32_t p = parts + 1; p < d->tokens[parts].next; p = d->tokens[p].next) {
            if (string(d, field(d, p, "key"), out, cap, 0) && media_key(out, "/library/parts/")) return 1;
        }
    }
    return 0;
}

static int read_track(const struct document *d, uint32_t row, struct px_track *track) {
    uint32_t kind = field(d, row, "type");
    if ((kind != J_NONE && !word(d, kind, "track")) ||
        !numeric_text(d, field(d, row, "ratingKey"), track->key, sizeof track->key)) return 0;
    string(d, field(d, row, "title"), track->title, sizeof track->title, 1);
    string(d, field(d, row, "originalTitle"), track->artist, sizeof track->artist, 1);
    if (!track->artist[0]) string(d, field(d, row, "grandparentTitle"), track->artist, sizeof track->artist, 1);
    string(d, field(d, row, "parentTitle"), track->album, sizeof track->album, 1);
    if (!numeric_text(d, field(d, row, "parentRatingKey"), track->album_key, sizeof track->album_key))
        track->album_key[0] = 0;
    uint32_t genre = first_object(d, field(d, row, "Genre"));
    string(d, field(d, genre, "tag"), track->genre, sizeof track->genre, 1);
    if (!string(d, field(d, row, "parentThumb"), track->thumb, sizeof track->thumb, 0) ||
        !media_key(track->thumb, "/library/metadata/")) {
        if (!string(d, field(d, row, "thumb"), track->thumb, sizeof track->thumb, 0) ||
            !media_key(track->thumb, "/library/metadata/")) track->thumb[0] = 0;
    }
    if (!part_key(d, row, track->part, sizeof track->part)) track->part[0] = 0;
    unsigned_field(d, field(d, row, "duration"), &track->duration_ms);
    unsigned_field(d, field(d, row, "parentIndex"), &track->disc);
    unsigned_field(d, field(d, row, "index"), &track->index);
    if (!track->title[0]) set_string(track->title, sizeof track->title, "Untitled track");
    if (!track->artist[0]) set_string(track->artist, sizeof track->artist, "Unknown artist");
    if (!track->album[0]) set_string(track->album, sizeof track->album, "Unknown album");
    return 1;
}

static uint64_t page_hash(const struct document *d) {
    uint64_t hash = UINT64_C(0xcbf29ce484222325);
    for (size_t i = 0; i < d->size; ++i) hash = (hash ^ d->bytes[i]) * UINT64_C(0x100000001b3);
    return hash;
}

static int add_track(struct px_catalog *out, size_t *capacity, const struct px_track *track,
                     char *error, size_t cap) {
    if (out->count >= MAX_ROWS) return fail(error, cap, "This library exceeds 120,000 tracks. Set a limit or select one library.");
    if (out->count == *capacity) {
        size_t next = *capacity ? 2 * *capacity : PAGE_ROWS;
        if (next > MAX_ROWS) next = MAX_ROWS;
        struct px_track *grown = realloc(out->tracks, next * sizeof *grown);
        if (!grown) return fail(error, cap, "Not enough memory to finish loading the library.");
        out->tracks = grown;
        *capacity = next;
    }
    out->tracks[out->count++] = *track;
    return 0;
}

static int load_tracks(struct px_catalog *out, size_t *capacity, const char *endpoint,
                       char *error, size_t cap) {
    char path[256];
    uint64_t previous_hash = 0;
    size_t start = 0;
    while (!out->server.limit || out->count < out->server.limit) {
        if (start > MAX_ROWS) return fail(error, cap, "Plex returned more than 120,000 tracks for this source.");
        unsigned rows = PAGE_ROWS;
        if (out->server.limit && out->server.limit - out->count < rows) rows = (unsigned)(out->server.limit - out->count);
        snprintf(path, sizeof path, "%s%cX-Plex-Container-Start=%zu&X-Plex-Container-Size=%u&includeMedia=1",
                 endpoint, strchr(endpoint, '?') ? '&' : '?', start, rows);
        struct document d = {0};
        if (document_get(&out->server, path, &d, error, cap)) return -1;
        uint32_t media = field(&d, 0, "MediaContainer");
        uint32_t items = field(&d, media, "Metadata");
        unsigned offset = 0, total = 0, page_size = 0;
        int has_offset = unsigned_field(&d, field(&d, media, "offset"), &offset);
        int has_total = unsigned_field(&d, field(&d, media, "totalSize"), &total);
        int has_size = unsigned_field(&d, field(&d, media, "size"), &page_size);
        if (!is(&d, media, J_OBJECT) || (items != J_NONE && !is(&d, items, J_ARRAY)) ||
            (items == J_NONE && ((has_size && page_size) || (has_total && total > start)))) {
            document_free(&d);
            return fail(error, cap, "Plex returned an incomplete track list.");
        }
        uint64_t hash = has_offset ? 0 : page_hash(&d);
        size_t received = 0;
        if (items != J_NONE) {
            for (uint32_t i = items + 1; i < d.tokens[items].next; i = d.tokens[i].next) {
                ++received;
                struct px_track track = {0};
                if (read_track(&d, i, &track) && (!out->server.limit || out->count < out->server.limit) &&
                    add_track(out, capacity, &track, error, cap)) {
                    document_free(&d);
                    return -1;
                }
            }
        }
        document_free(&d);
        if (!received) break;
        if ((!has_offset && start && hash == previous_hash) || (has_offset && offset != start))
            return fail(error, cap, "Plex did not advance to the next page of tracks.");
        previous_hash = hash;
        start += received;
        if (has_total && start >= total) break;
    }
    return 0;
}

static int load_playlist(struct px_catalog *out, size_t *capacity, char *error, size_t cap) {
    char id[32], endpoint[128];
    if (out->server.playlist_id[0]) {
        set_string(id, sizeof id, out->server.playlist_id);
        set_string(out->source, sizeof out->source, "Plex playlist");
    } else {
        struct document d = {0};
        if (document_get(&out->server, "/playlists?playlistType=audio", &d, error, cap)) return -1;
        uint32_t media = field(&d, 0, "MediaContainer");
        uint32_t items = field(&d, media, "Metadata");
        unsigned matches = 0;
        if (is(&d, items, J_ARRAY)) {
            for (uint32_t i = items + 1; i < d.tokens[items].next; i = d.tokens[i].next) {
                char title[256], key[32];
                if (!word(&d, field(&d, i, "playlistType"), "audio") ||
                    !string(&d, field(&d, i, "title"), title, sizeof title, 0) ||
                    !same_name(title, out->server.playlist) ||
                    !numeric_text(&d, field(&d, i, "ratingKey"), key, sizeof key)) continue;
                ++matches;
                set_string(id, sizeof id, key);
                string(&d, field(&d, i, "title"), out->source, sizeof out->source, 1);
            }
        }
        document_free(&d);
        if (matches != 1)
            return fail(error, cap, matches ? "More than one playlist matches. Set playlist_id in plex.txt."
                                            : "The music playlist in plex.txt was not found.");
    }
    snprintf(endpoint, sizeof endpoint, "/playlists/%s/items", id);
    return load_tracks(out, capacity, endpoint, error, cap);
}

static int compare_album(const void *a, const void *b) {
    const struct px_track *const *left = a;
    const struct px_track *const *right = b;
    return strcmp((*left)->album_key, (*right)->album_key);
}

static size_t fill_album_genre(const struct document *d, uint32_t row,
                               struct px_track *const *missing, size_t count) {
    char key[sizeof missing[0]->album_key], genre[sizeof missing[0]->genre];
    uint32_t tag = first_object(d, field(d, row, "Genre"));
    if (!string(d, field(d, tag, "tag"), genre, sizeof genre, 1) || !*genre ||
        !numeric_text(d, field(d, row, "ratingKey"), key, sizeof key)) return 0;
    size_t i = 0, end = count;
    while (i < end) {
        size_t mid = i + (end - i) / 2;
        if (strcmp(missing[mid]->album_key, key) < 0) i = mid + 1;
        else end = mid;
    }
    size_t filled = 0;
    for (; i < count && strcmp(missing[i]->album_key, key) == 0; ++i) {
        if (missing[i]->genre[0]) continue;
        set_string(missing[i]->genre, sizeof missing[i]->genre, genre);
        ++filled;
    }
    return filled;
}

static void load_album_genres(struct px_catalog *out, size_t first, const char *section) {
    size_t count = 0;
    for (size_t i = first; i < out->count; ++i) {
        const struct px_track *track = &out->tracks[i];
        if (!track->genre[0] && track->album_key[0]) ++count;
    }
    if (!count) return;
    struct px_track **missing = malloc(count * sizeof *missing);
    if (!missing) return;
    size_t stored = 0;
    for (size_t i = first; i < out->count; ++i) {
        struct px_track *track = &out->tracks[i];
        if (!track->genre[0] && track->album_key[0]) missing[stored++] = track;
    }
    qsort(missing, count, sizeof *missing, compare_album);
    size_t remaining = count, start = 0;
    uint64_t previous_hash = 0;
    while (remaining && start < MAX_ROWS) {
        char path[256], error[128];
        snprintf(path, sizeof path,
                 "/library/sections/%s/all?type=9&X-Plex-Container-Start=%zu&X-Plex-Container-Size=%u",
                 section, start, (unsigned)PAGE_ROWS);
        struct document d = {0};
        if (document_get(&out->server, path, &d, error, sizeof error)) break;
        uint32_t media = field(&d, 0, "MediaContainer");
        uint32_t items = field(&d, media, "Metadata");
        unsigned offset = 0, total = 0;
        int has_offset = unsigned_field(&d, field(&d, media, "offset"), &offset);
        int has_total = unsigned_field(&d, field(&d, media, "totalSize"), &total);
        uint64_t hash = has_offset ? 0 : page_hash(&d);
        size_t received = 0;
        if ((!has_offset || offset == start) && (!start || has_offset || hash != previous_hash) &&
            is(&d, items, J_ARRAY)) {
            for (uint32_t i = items + 1; i < d.tokens[items].next; i = d.tokens[i].next) {
                ++received;
                remaining -= fill_album_genre(&d, i, missing, count);
            }
        }
        document_free(&d);
        if (!received) break;
        previous_hash = hash;
        start += received;
        if (has_total && start >= total) break;
    }
    free(missing);
}

static int load_sections(struct px_catalog *out, size_t *capacity, char *error, size_t cap) {
    struct document d = {0};
    if (document_get(&out->server, "/library/sections", &d, error, cap)) return -1;
    uint32_t media = field(&d, 0, "MediaContainer");
    uint32_t list = field(&d, media, "Directory");
    struct section { char id[64], title[128]; };
    struct section *sections = NULL;
    size_t count = 0;
    size_t pick = SIZE_MAX;
    unsigned matches = 0;
    int exact = out->server.section_id[0] || out->server.library[0];
    if (is(&d, list, J_ARRAY)) {
        size_t slots = 0;
        for (uint32_t i = list + 1; i < d.tokens[list].next; i = d.tokens[i].next) ++slots;
        if (slots > MAX_SECTIONS) {
            document_free(&d);
            return fail(error, cap, "Plex returned too many media libraries.");
        }
        if (slots) sections = calloc(slots, sizeof *sections);
        if (slots && !sections) {
            document_free(&d);
            return fail(error, cap, "Not enough memory to read Plex libraries.");
        }
        for (uint32_t i = list + 1; i < d.tokens[list].next; i = d.tokens[i].next) {
            uint32_t kind = field(&d, i, "type");
            if (!word(&d, kind, "artist") && !word(&d, kind, "music")) continue;
            struct section *item = &sections[count];
            if (!numeric_text(&d, field(&d, i, "key"), item->id, sizeof item->id)) continue;
            string(&d, field(&d, i, "title"), item->title, sizeof item->title, 1);
            int match = out->server.section_id[0] ? strcmp(out->server.section_id, item->id) == 0 :
                        same_name(out->server.library[0] ? out->server.library : "Music", item->title);
            if (match) {
                pick = count;
                ++matches;
            }
            ++count;
        }
    }
    document_free(&d);
    if (!count || (exact && matches != 1)) {
        free(sections);
        if (matches > 1) return fail(error, cap, "More than one library matches. Set section_id in plex.txt.");
        return fail(error, cap, exact ? "The music library in plex.txt was not found."
                                      : "No music libraries are available to this Plex account.");
    }
    if (matches > 1) pick = SIZE_MAX;
    if (count == 1) pick = 0;
    size_t first = pick == SIZE_MAX ? 0 : pick;
    size_t last = pick == SIZE_MAX ? count : pick + 1;
    set_string(out->source, sizeof out->source,
               pick == SIZE_MAX ? "All music" : sections[pick].title[0] ? sections[pick].title : "Music library");
    int result = 0;
    for (size_t i = first; i < last && (!out->server.limit || out->count < out->server.limit); ++i) {
        char endpoint[128];
        snprintf(endpoint, sizeof endpoint, "/library/sections/%s/all?type=10", sections[i].id);
        size_t first_track = out->count;
        if ((result = load_tracks(out, capacity, endpoint, error, cap)) != 0) break;
        load_album_genres(out, first_track, sections[i].id);
    }
    free(sections);
    return result;
}

void px_catalog_free(struct px_catalog *catalog) {
    if (!catalog) return;
    free(catalog->tracks);
    memset(catalog, 0, sizeof *catalog);
}

int px_catalog_load(const char *config_path, struct px_catalog *out, char *error, size_t error_cap) {
    if (!out || !config_path) return fail(error, error_cap, "Missing Plex library configuration.");
    if (error && error_cap) error[0] = 0;
    struct px_catalog loaded = {0};
    size_t capacity = 0;
    int result = server_read(config_path, &loaded.server, error, error_cap);
    if (!result) {
        if (loaded.server.playlist[0] || loaded.server.playlist_id[0])
            result = load_playlist(&loaded, &capacity, error, error_cap);
        else result = load_sections(&loaded, &capacity, error, error_cap);
    }
    if (result) px_catalog_free(&loaded);
    else *out = loaded;
    return result;
}

int px_track_path(const struct px_server *server, const struct px_track *track,
                  char *path, size_t cap, char *error, size_t error_cap) {
    if (!server || !track || !path || !cap) return fail(error, error_cap, "No track is selected.");
    if (error && error_cap) error[0] = 0;
    path[0] = 0;
    if (media_key(track->part, "/library/parts/")) {
        if (set_string(path, cap, track->part) == 0) return 0;
        return fail(error, error_cap, "The Plex track path is too long.");
    }
    if (!digits(track->key)) return fail(error, error_cap, "This track has an invalid Plex ID.");
    char endpoint[128];
    snprintf(endpoint, sizeof endpoint, "/library/metadata/%s", track->key);
    struct document d = {0};
    if (document_get(server, endpoint, &d, error, error_cap)) return -1;
    uint32_t media = field(&d, 0, "MediaContainer");
    uint32_t items = field(&d, media, "Metadata");
    int ok = 0;
    if (is(&d, items, J_ARRAY)) {
        for (uint32_t i = items + 1; i < d.tokens[items].next; i = d.tokens[i].next) {
            char key[sizeof track->key];
            if (numeric_text(&d, field(&d, i, "ratingKey"), key, sizeof key) && !strcmp(key, track->key) &&
                part_key(&d, i, path, cap)) {
                ok = 1;
                break;
            }
        }
    }
    document_free(&d);
    if (!ok) path[0] = 0;
    return ok ? 0 : fail(error, error_cap, "Plex has no playable file for this track.");
}
