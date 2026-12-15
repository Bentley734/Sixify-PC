/* SDL3 is optional. Only VODKA's process uses this input path.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include <windows.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* VODKA reads SDL in parallel with Plexify's private XInput poll. Keep the
 * underlying phone at rest so it cannot beep or rumble on game input.
 * SDL's mappings are process-local and keyed by device GUID, not slot. */
enum pad_route { PAD_NORMAL, PAD_QUIET, PAD_STICKS };
struct pad_mapping {
    struct pad_mapping *next;
    enum pad_route route;
    char original[];
};
static struct pad_mapping *saved_mappings;

struct pad_api {
    void (*lock)(void);
    void (*unlock)(void);
    uint32_t *(*list)(int *);
    void *(*opened)(uint32_t);
    int (*type)(uint32_t);
    char *(*mapping)(uint32_t);
    int (*add)(const char *);
    void (*release)(void *);
    bool (*rumble)(void *,uint16_t,uint16_t,uint32_t);
    bool (*triggers)(void *,uint16_t,uint16_t,uint32_t);
};

static int pad_api(struct pad_api *api)
{
    HMODULE sdl = GetModuleHandleW(L"SDL3.dll");
    if (!sdl) return 0;
    api->lock = (void *)GetProcAddress(sdl,"SDL_LockJoysticks");
    api->unlock = (void *)GetProcAddress(sdl,"SDL_UnlockJoysticks");
    api->list = (void *)GetProcAddress(sdl,"SDL_GetGamepads");
    api->opened = (void *)GetProcAddress(sdl,"SDL_GetGamepadFromID");
    api->type = (void *)GetProcAddress(sdl,"SDL_GetGamepadTypeForID");
    api->mapping = (void *)GetProcAddress(sdl,"SDL_GetGamepadMappingForID");
    api->add = (void *)GetProcAddress(sdl,"SDL_AddGamepadMapping");
    api->release = (void *)GetProcAddress(sdl,"SDL_free");
    api->rumble = (void *)GetProcAddress(sdl,"SDL_RumbleGamepad");
    api->triggers = (void *)GetProcAddress(sdl,"SDL_RumbleGamepadTriggers");
    return api->lock && api->unlock && api->list && api->opened && api->type &&
           api->mapping && api->add && api->release;
}

/* While browsing, keep the accelerator, brake and both sticks with GTA.
 * Preserve axis numbers, split axes and inversion, but keep button and
 * hat bindings quiet even if the user assigned them to a gamepad axis. */
static int routed_axis(const char *field, enum pad_route route)
{
    if (*field == '+' || *field == '-') ++field;
    if (!strncmp(field,"righttrigger:",13)) field += 13;
    else if (route != PAD_STICKS) return 0;
    else if (!strncmp(field,"lefttrigger:",12)) field += 12;
    else if (!strncmp(field,"leftx:",6) || !strncmp(field,"lefty:",6)) field += 6;
    else if (!strncmp(field,"rightx:",7) || !strncmp(field,"righty:",7)) field += 7;
    else return 0;
    if (*field == '+' || *field == '-') ++field;
    return *field == 'a' && field[1] >= '0' && field[1] <= '9';
}

static int apply_route(const struct pad_api *api, const char *original, enum pad_route route)
{
    const char *name = strchr(original, ',');
    if (!name || name-original != 32) return 0;
    const char *fields = strchr(name+1, ',');
    if (!fields) return 0;
    ++fields;
    static const char platform[] = "platform:Windows,";
    /* Allow a trailing comma even if the final source field omitted it. */
    char *filtered = malloc(strlen(original)+1+sizeof platform);
    if (!filtered) return 0;
    size_t used = fields-original;
    memcpy(filtered,original,used);
    while (*fields) {
        size_t len = strcspn(fields,",");
        if (routed_axis(fields,route)) {
            memcpy(filtered+used,fields,len);
            used += len;
            filtered[used++] = ',';
        }
        fields += len;
        if (*fields) ++fields;
    }
    memcpy(filtered+used,platform,sizeof platform);
    int result = api->add(filtered);
    free(filtered);
    return result >= 0;
}

static void quiet_mapping(const struct pad_api *api, const char *mapping, enum pad_route route)
{
    /* Always derive both lock modes from the original, even if a pad
     * reconnects or the mode changes before all buttons are released. */
    for (struct pad_mapping *it = saved_mappings; it; it = it->next) {
        if (strncmp(it->original,mapping,33)) continue;
        if (it->route != route && apply_route(api,it->original,route)) it->route = route;
        return;
    }
    size_t size = strlen(mapping)+1;
    struct pad_mapping *saved = malloc(sizeof *saved+size);
    if (!saved) return;
    memcpy(saved->original,mapping,size);
    if (!apply_route(api,saved->original,route)) {
        free(saved);
        return;
    }
    saved->route = route;
    saved->next = saved_mappings;
    saved_mappings = saved;
}

/* Called by the single player worker on lock, during hotplug checks and on
 * unlock. Restoring by GUID also handles unplugging a pad while locked. */
static void quiet_pad(enum pad_route route, int buttons_held)
{
    if (route == PAD_NORMAL && (!saved_mappings || buttons_held)) return;
    struct pad_api api;
    if (!pad_api(&api)) return;
    if (route == PAD_NORMAL) {
        while (saved_mappings) {
            struct pad_mapping *it = saved_mappings;
            if (api.add(it->original) < 0) return; /* retry on the next poll */
            saved_mappings = it->next;
            free(it);
        }
        return;
    }

    /* Keep the borrowed gamepad valid during hotplug. VODKA owns SDL and
     * polls it on another thread. Do not open or close its controllers. */
    api.lock();
    int count = 0;
    uint32_t *ids = api.list(&count);
    for (int i = 0; ids && i < count; ++i) {
        /* SDL3 types 0..3 are unknown, standard, Xbox 360 and Xbox One.
         * Leave dedicated PlayStation and Nintendo mappings alone. */
        void *pad = api.opened(ids[i]);
        if (!pad || api.type(ids[i]) > 3) continue;
        /* Cancel any in-flight phone feedback, including trigger motors.
         * No system setting changes. Unlock leaves feedback to VODKA. */
        if (api.rumble) api.rumble(pad,0,0,0);
        if (api.triggers) api.triggers(pad,0,0,0);
        char *mapping = api.mapping(ids[i]);
        if (!mapping) continue;
        quiet_mapping(&api,mapping,route);
        api.release(mapping);
    }
    api.release(ids);
    api.unlock();
}

