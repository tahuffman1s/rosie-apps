/*
 * eros surface for libnsfb: the e-ink panel and the input devices of eros (the e-reader
 * operating system for the PocketBook InkPad Lite), for NetSurf's framebuffer front end.
 *
 * Copyright 2026 Travis Huffman
 * Licenced under the MIT License, as libnsfb is,
 *                http://www.opensource.org/licenses/mit-license.php
 * (so that it can be built into NetSurf, which is GPL version 2 only; the rest of the
 * rosie-apps repository is AGPL and must not be linked into it).
 *
 * Screen: /dev/fb0 is 1200x825, 8-bit grey, the panel's own (landscape) orientation. NetSurf
 * draws into a 825x1200 32-bit picture of the upright screen; `update` turns the changed area
 * to grey, writes it rotated into the framebuffer and remembers it; the areas are shown
 * (EROS_IOC_UPDATE, driver/kernel/eros_eink_uapi.h of eros) when NetSurf next waits for input,
 * so one redraw of a page is a few updates and not hundreds.
 *
 * Input: every /dev/input/event* node. A finger (multitouch protocol B, slot 0) is a mouse
 * that only exists while it clicks: a tap is a click at that spot, a vertical swipe turns the
 * page (Page Down / Page Up), which is what an e-ink screen can keep up with. The page keys
 * do the same; Home leaves the browser.
 *
 * Off the device (tests): with EROS_FB_SIM=<file.pgm> there is no framebuffer; the panel is
 * memory of 1200x825 and every time updates are shown the upright picture is written to that
 * file (binary PGM), and "<file.pgm>.log" gets a line per update. EROS_INPUT_DIR can then name
 * a folder with a FIFO called event0 that is fed `struct input_event` records.
 */

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <dirent.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <linux/fb.h>
#include <linux/input.h>

#include "libnsfb.h"
#include "libnsfb_plot.h"
#include "libnsfb_event.h"

#include "nsfb.h"
#include "surface.h"
#include "plot.h"

#define UNUSED(x) ((x) = (x))

/* driver/kernel/eros_eink_uapi.h */
#define EROS_WF_GC16 2
#define EROS_WF_GL16 3
#define EROS_UPD_FULL 0x01
#define EROS_UPD_AUTO_FAST 0x02
#define EROS_WAIT_ALL 0xffffffffu

struct eros_update_req {
    uint32_t x, y, width, height;
    uint32_t waveform;
    uint32_t flags;
    uint32_t marker;
    uint32_t reserved;
};

struct eros_wait {
    uint32_t marker;
    uint32_t timeout_ms;
};

struct eros_info {
    uint32_t width, height;
    uint32_t frame_rate;
    int32_t temperature;
    uint32_t state;
    uint32_t faults;
    uint32_t frames[16];
    char waveform_name[64];
};

#define EROS_IOC_UPDATE _IOW('F', 0xe0, struct eros_update_req)
#define EROS_IOC_WAIT _IOW('F', 0xe1, struct eros_wait)
#define EROS_IOC_INFO _IOR('F', 0xe2, struct eros_info)

#define MAXDEV 16
#define MAXDIRTY 8
#define QLEN 32

/* A finger that moved less than this (px) made a tap. */
#define TAP_SLOP 24
/* Updates of at least this share of the screen count as pages; every FULL_EVERY-th page is
 * shown with a full (flashing) refresh, which clears what partial updates leave behind. */
#define PAGE_SHARE_PCT 50
#define FULL_EVERY 8

struct eros_dev {
    int fd;
    int slot;      /* current ABS_MT_SLOT */
    bool down;     /* slot 0 has a finger */
    bool was_down; /* ... at the last SYN_REPORT */
    int x, y;
};

struct eros_state {
    int fb;
    uint8_t *map;
    size_t map_len;
    unsigned stride;
    unsigned panel_w, panel_h; /* the framebuffer's own size: 1200 x 825 */

    struct eros_dev dev[MAXDEV];
    int ndev;

    nsfb_bbox_t dirty[MAXDIRTY];
    int ndirty;
    bool first;
    unsigned pages;

    nsfb_event_t q[QLEN];
    int qhead, qlen;

    /* the finger: where it went down and where it is */
    int sx, sy, lx, ly;

    /* EROS_FB_SIM: the file the picture is written to (no framebuffer then) */
    const char *sim;
};

/* ------------------------------------------------------------------ events */

static void push(struct eros_state *st, const nsfb_event_t *ev)
{
    if (st->qlen == QLEN) {
        return;
    }
    st->q[(st->qhead + st->qlen) % QLEN] = *ev;
    st->qlen++;
}

static bool pop(struct eros_state *st, nsfb_event_t *ev)
{
    if (st->qlen == 0) {
        return false;
    }
    *ev = st->q[st->qhead];
    st->qhead = (st->qhead + 1) % QLEN;
    st->qlen--;
    return true;
}

static void push_key(struct eros_state *st, enum nsfb_key_code_e code)
{
    nsfb_event_t ev;
    ev.type = NSFB_EVENT_KEY_DOWN;
    ev.value.keycode = code;
    push(st, &ev);
    ev.type = NSFB_EVENT_KEY_UP;
    push(st, &ev);
}

static void push_move(struct eros_state *st, int x, int y)
{
    nsfb_event_t ev;
    ev.type = NSFB_EVENT_MOVE_ABSOLUTE;
    ev.value.vector.x = x;
    ev.value.vector.y = y;
    ev.value.vector.z = 0;
    push(st, &ev);
}

/* The finger left the screen: what did it do? */
static void finger_up(struct eros_state *st)
{
    int dx = st->lx - st->sx;
    int dy = st->ly - st->sy;

    if (abs(dx) < TAP_SLOP && abs(dy) < TAP_SLOP) {
        push_move(st, st->sx, st->sy);
        push_key(st, NSFB_KEY_MOUSE_1);
    } else if (abs(dy) > abs(dx)) {
        /* Like paper: pushing the page up shows what is below. */
        push_move(st, st->sx, st->sy);
        push_key(st, dy < 0 ? NSFB_KEY_PAGEDOWN : NSFB_KEY_PAGEUP);
    }
}

static void device_key(struct eros_state *st, unsigned code)
{
    nsfb_event_t ev;

    switch (code) {
    case 104: /* KEY_PAGEDOWN */
    case 403: /* KEY_CHANNELDOWN: the forward key of some units */
        push_key(st, NSFB_KEY_PAGEDOWN);
        break;
    case 109: /* KEY_PAGEUP */
    case 115:
    case 402:
        push_key(st, NSFB_KEY_PAGEUP);
        break;
    case 114: /* the Home key */
    case 102:
        ev.type = NSFB_EVENT_CONTROL;
        ev.value.controlcode = NSFB_CONTROL_QUIT;
        push(st, &ev);
        break;
    default:
        break;
    }
}

static void device_event(struct eros_state *st, struct eros_dev *d, const struct input_event *ie)
{
    switch (ie->type) {
    case EV_ABS:
        if (ie->code == ABS_MT_SLOT) {
            d->slot = ie->value;
        } else if (d->slot != 0) {
            /* a second finger: not used */
        } else if (ie->code == ABS_MT_TRACKING_ID) {
            d->down = ie->value >= 0;
        } else if (ie->code == ABS_MT_POSITION_X) {
            d->x = ie->value;
        } else if (ie->code == ABS_MT_POSITION_Y) {
            d->y = ie->value;
        }
        break;
    case EV_KEY:
        if (ie->value == 1) {
            device_key(st, ie->code);
        }
        break;
    case EV_SYN:
        if (ie->code != SYN_REPORT) {
            break;
        }
        if (d->down && !d->was_down) {
            st->sx = st->lx = d->x;
            st->sy = st->ly = d->y;
        } else if (d->down) {
            st->lx = d->x;
            st->ly = d->y;
        } else if (d->was_down) {
            finger_up(st);
        }
        d->was_down = d->down;
        break;
    default:
        break;
    }
}

static void open_devices(struct eros_state *st)
{
    const char *dir = getenv("EROS_INPUT_DIR");
    DIR *dp;
    struct dirent *de;
    char path[512];

    if (dir == NULL || dir[0] == 0) {
        dir = "/dev/input";
    }
    dp = opendir(dir);
    if (dp == NULL) {
        return;
    }
    while ((de = readdir(dp)) != NULL && st->ndev < MAXDEV) {
        int fd;
        if (strncmp(de->d_name, "event", 5) != 0) {
            continue;
        }
        snprintf(path, sizeof path, "%s/%s", dir, de->d_name);
        /* read and write: a FIFO (tests) then never reports end of file */
        fd = open(path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
        if (fd < 0) {
            fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        }
        if (fd < 0) {
            continue;
        }
        memset(&st->dev[st->ndev], 0, sizeof st->dev[0]);
        st->dev[st->ndev].fd = fd;
        st->ndev++;
    }
    closedir(dp);
}

/* ------------------------------------------------------------------ screen */

static bool touches(const nsfb_bbox_t *a, const nsfb_bbox_t *b)
{
    return a->x0 <= b->x1 && b->x0 <= a->x1 && a->y0 <= b->y1 && b->y0 <= a->y1;
}

static void join(nsfb_bbox_t *a, const nsfb_bbox_t *b)
{
    if (b->x0 < a->x0) a->x0 = b->x0;
    if (b->y0 < a->y0) a->y0 = b->y0;
    if (b->x1 > a->x1) a->x1 = b->x1;
    if (b->y1 > a->y1) a->y1 = b->y1;
}

static void add_dirty(struct eros_state *st, const nsfb_bbox_t *box)
{
    int i;

    for (i = 0; i < st->ndirty; i++) {
        if (touches(&st->dirty[i], box)) {
            int j;
            join(&st->dirty[i], box);
            /* It may now reach others. */
            for (j = 0; j < st->ndirty; j++) {
                if (j != i && touches(&st->dirty[i], &st->dirty[j])) {
                    join(&st->dirty[i], &st->dirty[j]);
                    st->dirty[j] = st->dirty[st->ndirty - 1];
                    st->ndirty--;
                    if (i == st->ndirty) {
                        i = j;
                    }
                    j = -1;
                }
            }
            return;
        }
    }
    if (st->ndirty == MAXDIRTY) {
        join(&st->dirty[0], box);
        return;
    }
    st->dirty[st->ndirty++] = *box;
}

static void show(struct eros_state *st, nsfb_t *nsfb, const nsfb_bbox_t *b, bool full)
{
    struct eros_update_req req;
    int w = b->x1 - b->x0;
    int h = b->y1 - b->y0;

    UNUSED(nsfb);
    if (w <= 0 || h <= 0) {
        return;
    }
    if (st->sim != NULL) {
        char name[600];
        FILE *f;
        snprintf(name, sizeof name, "%s.log", st->sim);
        f = fopen(name, "a");
        if (f != NULL) {
            fprintf(f, "%s %d %d %d %d\n", full ? "full" : "part", b->x0, b->y0, w, h);
            fclose(f);
        }
        return;
    }
    /* upright (x, y, w, h) is the panel's (y, H - x - w, h, w) */
    req.x = b->y0;
    req.y = st->panel_h - b->x0 - w;
    req.width = h;
    req.height = w;
    req.waveform = full ? EROS_WF_GC16 : EROS_WF_GL16;
    req.flags = full ? EROS_UPD_FULL : EROS_UPD_AUTO_FAST;
    req.marker = 0;
    req.reserved = 0;
    while (ioctl(st->fb, EROS_IOC_UPDATE, &req) < 0) {
        if (errno == EINTR) {
            continue;
        }
        if (errno == EBUSY) {
            /* 64 updates in flight: let some end */
            struct eros_wait wt = { EROS_WAIT_ALL, 2000 };
            ioctl(st->fb, EROS_IOC_WAIT, &wt);
            continue;
        }
        break;
    }
}

/* EROS_FB_SIM: the panel's content, upright, as a PGM. */
static void sim_dump(struct eros_state *st, nsfb_t *nsfb)
{
    FILE *f = fopen(st->sim, "wb");
    int x, y;
    unsigned last_row = st->panel_h - 1;

    if (f == NULL) {
        return;
    }
    fprintf(f, "P5\n%d %d\n255\n", nsfb->width, nsfb->height);
    for (y = 0; y < nsfb->height; y++) {
        for (x = 0; x < nsfb->width; x++) {
            fputc(st->map[(size_t)(last_row - x) * st->stride + y], f);
        }
    }
    fclose(f);
}

static void flush(struct eros_state *st, nsfb_t *nsfb)
{
    int i;
    long screen = (long)nsfb->width * nsfb->height;

    if (st->ndirty == 0) {
        return;
    }
    if (st->sim != NULL) {
        sim_dump(st, nsfb);
    }
    if (st->first) {
        /* Whatever was on the panel (Rosie's screen) goes in one clean refresh. */
        nsfb_bbox_t all = { 0, 0, nsfb->width, nsfb->height };
        show(st, nsfb, &all, true);
        st->first = false;
        st->ndirty = 0;
        return;
    }
    for (i = 0; i < st->ndirty; i++) {
        const nsfb_bbox_t *b = &st->dirty[i];
        long area = (long)(b->x1 - b->x0) * (b->y1 - b->y0);
        bool full = false;
        if (area * 100 >= screen * PAGE_SHARE_PCT) {
            st->pages++;
            if (st->pages % FULL_EVERY == 0) {
                full = true;
            }
        }
        show(st, nsfb, b, full);
    }
    st->ndirty = 0;
}

/* ------------------------------------------------------------------ surface */

static int eros_defaults(nsfb_t *nsfb)
{
    struct eros_state *st = calloc(1, sizeof *st);

    if (st == NULL) {
        return -1;
    }
    st->fb = -1;
    nsfb->surface_priv = st;
    /* until the panel says otherwise */
    nsfb->width = 825;
    nsfb->height = 1200;
    nsfb->format = NSFB_FMT_XBGR8888;
    select_plotters(nsfb);
    return 0;
}

static int eros_initialise(nsfb_t *nsfb)
{
    struct eros_state *st = nsfb->surface_priv;
    struct eros_info info;
    struct fb_fix_screeninfo fix;
    const char *path = getenv("EROS_FB");
    size_t size;

    if (st == NULL) {
        return -1;
    }
    if (path == NULL || path[0] == 0) {
        path = "/dev/fb0";
    }
    st->sim = getenv("EROS_FB_SIM");
    if (st->sim != NULL && st->sim[0] == 0) {
        st->sim = NULL;
    }
    if (st->sim != NULL) {
        st->panel_w = 1200;
        st->panel_h = 825;
        st->stride = 1200;
        st->map_len = (size_t)st->stride * st->panel_h;
        st->map = malloc(st->map_len);
        if (st->map == NULL) {
            return -1;
        }
        memset(st->map, 0xff, st->map_len);
        goto mapped;
    }
    st->fb = open(path, O_RDWR | O_CLOEXEC);
    if (st->fb < 0) {
        fprintf(stderr, "eros surface: %s: %s\n", path, strerror(errno));
        return -1;
    }
    memset(&info, 0, sizeof info);
    memset(&fix, 0, sizeof fix);
    if (ioctl(st->fb, EROS_IOC_INFO, &info) < 0 || ioctl(st->fb, FBIOGET_FSCREENINFO, &fix) < 0 ||
        info.width == 0 || info.height == 0 || fix.line_length < info.width) {
        fprintf(stderr, "eros surface: %s is not the eros e-ink framebuffer\n", path);
        close(st->fb);
        st->fb = -1;
        return -1;
    }
    st->panel_w = info.width;
    st->panel_h = info.height;
    st->stride = fix.line_length;
    st->map_len = (size_t)st->stride * st->panel_h;
    st->map = mmap(NULL, st->map_len, PROT_READ | PROT_WRITE, MAP_SHARED, st->fb, 0);
    if (st->map == MAP_FAILED) {
        fprintf(stderr, "eros surface: mmap: %s\n", strerror(errno));
        close(st->fb);
        st->fb = -1;
        return -1;
    }

mapped:
    /* upright: the panel turned a quarter */
    nsfb->width = st->panel_h;
    nsfb->height = st->panel_w;
    select_plotters(nsfb);
    size = (size_t)nsfb->width * nsfb->height * nsfb->bpp / 8;
    nsfb->ptr = malloc(size);
    if (nsfb->ptr == NULL) {
        return -1;
    }
    memset(nsfb->ptr, 0xff, size);
    nsfb->linelen = nsfb->width * nsfb->bpp / 8;

    st->first = true;
    open_devices(st);
    return 0;
}

static int eros_finalise(nsfb_t *nsfb)
{
    struct eros_state *st = nsfb->surface_priv;
    int i;

    if (st == NULL) {
        return 0;
    }
    if (st->fb >= 0) {
        struct eros_wait wt = { EROS_WAIT_ALL, 2000 };
        flush(st, nsfb);
        ioctl(st->fb, EROS_IOC_WAIT, &wt);
        munmap(st->map, st->map_len);
        close(st->fb);
    } else if (st->sim != NULL) {
        flush(st, nsfb);
        free(st->map);
    }
    for (i = 0; i < st->ndev; i++) {
        close(st->dev[i].fd);
    }
    free(nsfb->ptr);
    nsfb->ptr = NULL;
    free(st);
    nsfb->surface_priv = NULL;
    return 0;
}

/* The size is the panel's; only a 32-bit format can be asked for. */
static int eros_set_geometry(nsfb_t *nsfb, int width, int height, enum nsfb_format_e format)
{
    UNUSED(width);
    UNUSED(height);
    if (nsfb->ptr != NULL) {
        /* after initialise the picture is fixed */
        return format == NSFB_FMT_ANY || format == nsfb->format ? 0 : -1;
    }
    switch (format) {
    case NSFB_FMT_XBGR8888:
    case NSFB_FMT_ABGR8888:
    case NSFB_FMT_XRGB8888:
    case NSFB_FMT_ARGB8888:
        nsfb->format = format;
        break;
    default:
        nsfb->format = NSFB_FMT_XBGR8888;
        break;
    }
    select_plotters(nsfb);
    return 0;
}

static bool eros_input(nsfb_t *nsfb, nsfb_event_t *event, int timeout)
{
    struct eros_state *st = nsfb->surface_priv;
    struct pollfd fds[MAXDEV];
    int i, n;

    if (st == NULL) {
        return false;
    }
    /* NetSurf has drawn what it wanted and now waits: show it. */
    flush(st, nsfb);
    if (pop(st, event)) {
        return true;
    }
    for (i = 0; i < st->ndev; i++) {
        fds[i].fd = st->dev[i].fd;
        fds[i].events = POLLIN;
        fds[i].revents = 0;
    }
    n = poll(fds, st->ndev, timeout);
    if (n <= 0) {
        if (n == 0 && timeout > 0) {
            event->type = NSFB_EVENT_CONTROL;
            event->value.controlcode = NSFB_CONTROL_TIMEOUT;
            return true;
        }
        return false;
    }
    for (i = 0; i < st->ndev; i++) {
        struct input_event ie[32];
        ssize_t got;
        if ((fds[i].revents & POLLIN) == 0) {
            continue;
        }
        while ((got = read(st->dev[i].fd, ie, sizeof ie)) > 0) {
            size_t k, cnt = (size_t)got / sizeof ie[0];
            for (k = 0; k < cnt; k++) {
                device_event(st, &st->dev[i], &ie[k]);
            }
        }
    }
    return pop(st, event);
}

static int eros_claim(nsfb_t *nsfb, nsfb_bbox_t *box)
{
    UNUSED(nsfb);
    UNUSED(box);
    return 0;
}

static int eros_update(nsfb_t *nsfb, nsfb_bbox_t *box)
{
    struct eros_state *st = nsfb->surface_priv;
    nsfb_bbox_t b = *box;
    bool bgr;
    int x, y;
    unsigned last_row;

    if (st == NULL || st->map == NULL) {
        return 0;
    }
    if (b.x0 < 0) b.x0 = 0;
    if (b.y0 < 0) b.y0 = 0;
    if (b.x1 > nsfb->width) b.x1 = nsfb->width;
    if (b.y1 > nsfb->height) b.y1 = nsfb->height;
    if (b.x0 >= b.x1 || b.y0 >= b.y1) {
        return 0;
    }
    /* XBGR8888 is bytes R G B X in memory, XRGB8888 is B G R X. */
    bgr = nsfb->format == NSFB_FMT_XRGB8888 || nsfb->format == NSFB_FMT_ARGB8888;
    last_row = st->panel_h - 1;
    for (y = b.y0; y < b.y1; y++) {
        const uint8_t *src = nsfb->ptr + (size_t)y * nsfb->linelen + (size_t)b.x0 * 4;
        for (x = b.x0; x < b.x1; x++, src += 4) {
            unsigned r = bgr ? src[2] : src[0];
            unsigned g = src[1];
            unsigned bl = bgr ? src[0] : src[2];
            st->map[(size_t)(last_row - x) * st->stride + y] = (uint8_t)((r * 77 + g * 150 + bl * 29) >> 8);
        }
    }
    add_dirty(st, &b);
    return 0;
}

/* No pointer on a touch screen. */
static int eros_cursor(nsfb_t *nsfb, struct nsfb_cursor_s *cursor)
{
    UNUSED(nsfb);
    UNUSED(cursor);
    return true;
}

const nsfb_surface_rtns_t eros_rtns = {
    .defaults = eros_defaults,
    .initialise = eros_initialise,
    .finalise = eros_finalise,
    .geometry = eros_set_geometry,
    .input = eros_input,
    .claim = eros_claim,
    .update = eros_update,
    .cursor = eros_cursor,
};

/* The "Linux framebuffer" slot of libnsfb's surface kinds, which nothing else uses. */
NSFB_SURFACE_DEF(eros, NSFB_SURFACE_LINUX, &eros_rtns)
