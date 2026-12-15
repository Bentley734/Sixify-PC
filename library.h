#ifndef PLEXIFY_LIBRARY_H
#define PLEXIFY_LIBRARY_H

#include <stddef.h>

struct px_server {
    char url[512];
    char token[2049];
    char section_id[64];
    char library[128];
    char playlist[256];
    char playlist_id[32];
    size_t limit;
};

struct px_track {
    char key[32];
    char album_key[32];
    char title[192];
    char artist[160];
    char album[160];
    char genre[80];
    char thumb[256];
    char part[256];
    unsigned duration_ms;
    unsigned disc;
    unsigned index;
};

struct px_catalog {
    struct px_server server;
    struct px_track *tracks;
    size_t count;
    char source[128];
};

/* config_path is UTF-8. Return 0 on success and a user-facing error on failure.
 * Start with an empty output catalog. The caller owns a successful catalog
 * and its track array. */
int px_catalog_load(const char *config_path, struct px_catalog *out, char *error, size_t error_cap);
void px_catalog_free(struct px_catalog *catalog);

/* The returned media key is relative to the configured Plex origin. */
int px_track_path(const struct px_server *server, const struct px_track *track,
                  char *path, size_t cap, char *error, size_t error_cap);
int px_path_valid(const char *path);

/* Implemented by the HTTP adapter. It returns an owned byte array on success. */
int px_http_get(const struct px_server *server, const char *path, unsigned char **bytes,
                size_t *size, size_t max, char *error, size_t error_cap);

#endif
