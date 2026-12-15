/* Plexify PC transport. SPDX-License-Identifier: GPL-3.0-or-later */
#include "http.h"
#include <windows.h>
#include <winhttp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct px_stream {
    HINTERNET session, connection, request;
    uint64_t remaining; /* UINT64_MAX for chunked responses. */
};

void px_stream_close(struct px_stream *s)
{
    if (!s) return;
    if (s->request) WinHttpCloseHandle(s->request);
    if (s->connection) WinHttpCloseHandle(s->connection);
    if (s->session) WinHttpCloseHandle(s->session);
    free(s);
}

struct px_stream *px_stream_open(const struct px_server *server, const char *path,
                                 char *error, size_t cap)
{
    struct px_stream *s = NULL;
    const char *message = "Check the Plex server URL and token";
    wchar_t url[512], host[512], target[2048], headers[3072];
    URL_COMPONENTS parts = {
        .dwStructSize = sizeof parts, .lpszHostName = host, .dwHostNameLength = ARRAYSIZE(host),
        .dwUserNameLength = 1, .dwPasswordLength = 1, .dwUrlPathLength = 1, .dwExtraInfoLength = 1
    };
    if (!server || !server->token[0] || !px_path_valid(path) ||
        !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, server->url, -1, url, ARRAYSIZE(url)) ||
        !MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, target, ARRAYSIZE(target)) ||
        !WinHttpCrackUrl(url, 0, 0, &parts) || !parts.dwHostNameLength ||
        parts.dwUserNameLength || parts.dwPasswordLength || parts.dwUrlPathLength || parts.dwExtraInfoLength ||
        (parts.nScheme != INTERNET_SCHEME_HTTP && parts.nScheme != INTERNET_SCHEME_HTTPS)) goto fail;
    for (const unsigned char *p = (const unsigned char *)server->token; *p; ++p)
        if (*p < 33 || *p > 126) goto fail;

    /* Only the configured origin gets the token. Use the system trust store
       for TLS, never follow a redirect, never echo headers or URLs in errors. */
    const char *accept = !strncmp(path, "/music/", 7) || !strncmp(path, "/library/parts/", 15)
        ? "audio/mpeg, */*;q=0.5" : "application/json, image/*, */*;q=0.5";
    char ascii[ARRAYSIZE(headers)];
    int n = snprintf(ascii, sizeof ascii,
        "Accept: %s\r\nX-Plex-Token: %s\r\nX-Plex-Product: Plexify\r\n"
        "X-Plex-Client-Identifier: plexify-pc\r\nX-Plex-Platform: Windows\r\n"
        "X-Plex-Client-Profile-Name: Generic\r\n"
        "X-Plex-Client-Profile-Extra: add-transcode-target(type=musicProfile&context=streaming"
        "&protocol=http&container=mp3&audioCodec=mp3&replace=true)\r\n", accept, server->token);
    if (n < 0 || (size_t)n >= sizeof ascii ||
        !MultiByteToWideChar(CP_UTF8, 0, ascii, -1, headers, ARRAYSIZE(headers))) goto fail;

    message = "Could not connect to Plex";
    s = calloc(1, sizeof *s);
    if (!s) goto fail;
    s->session = WinHttpOpen(L"Plexify/PC", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    if (!s->session || !WinHttpSetTimeouts(s->session, 4000, 4000, 4000, 6000)) goto fail;
    s->connection = WinHttpConnect(s->session, host, parts.nPort, 0);
    if (!s->connection) goto fail;
    DWORD flags = WINHTTP_FLAG_ESCAPE_DISABLE;
    if (parts.nScheme == INTERNET_SCHEME_HTTPS) flags |= WINHTTP_FLAG_SECURE;
    s->request = WinHttpOpenRequest(s->connection, L"GET", target, NULL, NULL, NULL, flags);
    DWORD disable = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
    if (!s->request ||
        !WinHttpSetOption(s->request, WINHTTP_OPTION_DISABLE_FEATURE, &disable, sizeof disable) ||
        !WinHttpSendRequest(s->request, headers, (DWORD)n, NULL, 0, 0, 0) ||
        !WinHttpReceiveResponse(s->request, NULL)) goto fail;
    DWORD status, length = sizeof status;
    if (!WinHttpQueryHeaders(s->request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                             NULL, &status, &length, NULL)) goto fail;
    if (status != 200) {
        message = status == 401 || status == 403 ? "Plex rejected the saved token" :
                  status >= 300 && status < 400 ? "Plex redirected the request. Check the server URL" :
                  "Plex could not provide this content";
        goto fail;
    }
    length = sizeof s->remaining;
    if (!WinHttpQueryHeaders(s->request, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
                             NULL, &s->remaining, &length, NULL)) s->remaining = UINT64_MAX;
    if (error && cap) error[0] = 0;
    return s;

fail:
    px_stream_close(s);
    if (error && cap) snprintf(error, cap, "%s", message);
    return NULL;
}

int px_stream_read(struct px_stream *s, void *data, size_t size)
{
    if (!size || !s->remaining) return 0;
    if (size > s->remaining) size = (size_t)s->remaining;
    if (size > 65536) size = 65536;
    DWORD got;
    if (!WinHttpReadData(s->request, data, (DWORD)size, &got)) return -1;
    if (s->remaining != UINT64_MAX) {
        if (!got) return -1;
        s->remaining -= got;
    }
    return (int)got;
}

int px_http_get(const struct px_server *server, const char *path, unsigned char **bytes,
                size_t *size, size_t max, char *error, size_t cap)
{
    *bytes = NULL;
    *size = 0;
    if (!max || max == SIZE_MAX) return -1;
    struct px_stream *s = px_stream_open(server, path, error, cap);
    if (!s) return -1;
    size_t used = 0, allocated = 0;
    unsigned char *data = NULL;
    const char *message = "Plex response is too large";
    if (s->remaining != UINT64_MAX && s->remaining > max) goto fail;
    /* Leave room for the final NUL and detect an oversized chunked body. */
    for (;;) {
        if (used == allocated) {
            size_t next = allocated ? allocated * 2 : 16384;
            if (next < allocated || next > max + 1) next = max + 1;
            unsigned char *larger = realloc(data, next);
            if (!larger) { message = "Out of memory"; goto fail; }
            data = larger;
            allocated = next;
        }
        int got = px_stream_read(s, data + used, allocated - used);
        if (got < 0) { message = "Plex download interrupted"; goto fail; }
        if (!got) break;
        used += (size_t)got;
        if (used > max) goto fail;
    }
    px_stream_close(s);
    data[used] = 0;
    *bytes = data;
    *size = used;
    return 0;

fail:
    px_stream_close(s);
    free(data);
    if (error && cap) snprintf(error, cap, "%s", message);
    return -1;
}
