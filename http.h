/* SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef PLEXIFY_HTTP_H
#define PLEXIFY_HTTP_H

#include "library.h"

struct px_stream;

/* A stream owns one synchronous WinHTTP request. Use on a worker only. */
struct px_stream *px_stream_open(const struct px_server *server, const char *path,
                                 char *error, size_t cap);
/* Short reads are normal. Zero indicates EOF, negative indicates a failure. */
int px_stream_read(struct px_stream *stream, void *data, size_t size);
void px_stream_close(struct px_stream *stream);

#endif
