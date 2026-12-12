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
#include <time.h>
#include <sys/wait.h>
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
/* A swipe down that starts this near the top edge is Rosie's (its quick settings open over
 * the app): QUICK_EDGE of Rosie's app host. */
#define ROSIE_EDGE 120
/* Updates of at least this share of the screen count as pages; every FULL_EVERY-th page is
 * shown with a full (flashing) refresh, which clears what partial updates leave behind. */
#define PAGE_SHARE_PCT 50
#define FULL_EVERY 8

struct eros_dev {
    int fd;
    int num;       /* the N of /dev/input/eventN */
    bool keyboard; /* a keyboard with letters (USB): its keys are typed, not the device's */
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

    bool want_sleep;  /* the Power key went down */
    time_t scanned;   /* when the input folder was last looked at */

    /* Rosie's keyboard (see "keyboard" below) */
    int kb_fd;        /* where to ask for it; -1: Rosie offers none */
    int kb_top;       /* its first row while it is asked for; -1: not asked for */
    bool kb_tell;     /* the request goes out with the next picture */
};

static struct eros_state *the_state;

/* How many keyboards are attached: the on-screen keyboard stays away while there is one.
 * Read by NetSurf's front end (eros_ui.c). */
int eros_surface_keyboards;

/* Rosie looks for this in an app's program: an app that has it reads USB keyboards itself;
 * for one that has not, Rosie takes the keyboards and sends page keys only
 * (rosie_app::SDK_INPUT_MARK). */
const char eros_rosie_input_mark[] __attribute__((used)) = "rosie-sdk-input:typed:1";
/* read through this at start, so that no compiler or linker drops the text */
static const char *volatile rosie_input_mark = eros_rosie_input_mark;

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

    if (st->kb_top >= 0 && st->sy >= st->kb_top) {
        /* it began on Rosie's keyboard */
        return;
    }
    if (abs(dx) < TAP_SLOP && abs(dy) < TAP_SLOP) {
        push_move(st, st->sx, st->sy);
        push_key(st, NSFB_KEY_MOUSE_1);
    } else if (abs(dy) > abs(dx)) {
        if (dy > 0 && st->sy < ROSIE_EDGE) {
            return;
        }
        /* Like paper: pushing the page up shows what is below. */
        push_move(st, st->sx, st->sy);
        push_key(st, dy < 0 ? NSFB_KEY_PAGEDOWN : NSFB_KEY_PAGEUP);
    } else {
        /* Sideways, for a page wider than the screen: pushing it left shows what is to
         * the right. F13 and F14 are the front end's "page left" and "page right". */
        push_move(st, st->sx, st->sy);
        push_key(st, dx < 0 ? NSFB_KEY_F14 : NSFB_KEY_F13);
    }
}

/* ------------------------------------------------------------------ keyboard
 *
 * The on-screen keyboard is Rosie's, the same in every app. This program asks for it through
 * the file named by ROSIE_KEYBOARD ("show <first row> <cursor keys> <enter text>" and "hide",
 * a line each) and leaves the rows free: nothing drawn there reaches the panel, and touches
 * there are Rosie's. Rosie draws the keyboard and sends each key as an EV_MSC record on its
 * input node (code 0x40, the value being the character; rosie_app::keyboard has the rest). */

#define ROSIE_KB_H 400      /* rosie_ui::widget::KEYBOARD_H */
#define MSC_SOFT_KEY 0x40

/* Called when the keyboard's own "put away" key was pressed (set by the front end). */
void (*eros_surface_keyboard_hidden)(void);

static void kb_say(struct eros_state *st, const char *line)
{
    if (st->kb_fd >= 0) {
        ssize_t n = write(st->kb_fd, line, strlen(line));
        (void)n; /* a lost line costs the keyboard, nothing else */
    }
}

/* The picture is on the panel: now Rosie may draw the keyboard that was asked for. */
static void kb_tell(struct eros_state *st)
{
    char line[48];

    if (!st->kb_tell) {
        return;
    }
    st->kb_tell = false;
    snprintf(line, sizeof line, "show %d 1 \n", st->kb_top);
    kb_say(st, line);
}

/* Does Rosie offer its keyboard here? Without it there is none (an old Rosie, the simulator). */
bool eros_surface_has_keyboard(void)
{
    return the_state != NULL && the_state->kb_fd >= 0;
}

int eros_surface_keyboard_height(void)
{
    return ROSIE_KB_H;
}

/* Ask for the keyboard in the rows from `top` down, or (top < 0) give the rows back. */
void eros_surface_keyboard(int top)
{
    struct eros_state *st = the_state;

    if (st == NULL || st->kb_fd < 0) {
        return;
    }
    if (top < 0) {
        if (st->kb_top >= 0 && !st->kb_tell) {
            kb_say(st, "hide\n");
        }
        st->kb_top = -1;
        st->kb_tell = false;
        return;
    }
    if (st->kb_top != top) {
        st->kb_top = top;
        /* said once what is above it has been shown: Rosie draws over what is there then */
        st->kb_tell = true;
    }
}

/* A key of Rosie's keyboard: NetSurf takes the keys of a US keyboard, so a character goes as
 * the key that types it, with Shift where it needs it. */
static void soft_key(struct eros_state *st, int value)
{
    static const char plain[] = "`1234567890-=[]\\;',./";
    static const char shifted[] = "~!@#$%^&*()_+{}|:\"<>?";
    nsfb_event_t ev;
    enum nsfb_key_code_e k = NSFB_KEY_UNKNOWN;
    bool shift = false;
    const char *at;

    switch (value) {
    case 0x08: k = NSFB_KEY_BACKSPACE; break;
    case 0x0d: k = NSFB_KEY_RETURN; break;
    case 0x02: k = NSFB_KEY_LEFT; break;
    case 0x06: k = NSFB_KEY_RIGHT; break;
    case 0x1b:
        if (eros_surface_keyboard_hidden != NULL) {
            eros_surface_keyboard_hidden();
        }
        return;
    default:
        if (value >= 'A' && value <= 'Z') {
            k = (enum nsfb_key_code_e)(value - 'A' + 'a');
            shift = true;
        } else if (value > ' ' && value < 0x7f && (at = strchr(shifted, value)) != NULL) {
            k = (enum nsfb_key_code_e)plain[at - shifted];
            shift = true;
        } else if (value >= ' ' && value < 0x7f) {
            k = (enum nsfb_key_code_e)value; /* libnsfb names these keys by their character */
        }
        break;
    }
    if (k == NSFB_KEY_UNKNOWN) {
        return;
    }
    if (shift) {
        ev.type = NSFB_EVENT_KEY_DOWN;
        ev.value.keycode = NSFB_KEY_LSHIFT;
        push(st, &ev);
    }
    push_key(st, k);
    if (shift) {
        ev.type = NSFB_EVENT_KEY_UP;
        ev.value.keycode = NSFB_KEY_LSHIFT;
        push(st, &ev);
    }
}

/* A USB keyboard's key (evdev code) as libnsfb names it; NSFB_KEY_UNKNOWN: not one we pass. */
static enum nsfb_key_code_e typed_key(unsigned code)
{
    static const char row1[] = "1234567890";  /* codes 2.. */
    static const char row2[] = "qwertyuiop";  /* 16.. */
    static const char row3[] = "asdfghjkl";   /* 30.. */
    static const char row4[] = "zxcvbnm";     /* 44.. */

    if (code >= 2 && code <= 11) return (enum nsfb_key_code_e)row1[code - 2];
    if (code >= 16 && code <= 25) return (enum nsfb_key_code_e)row2[code - 16];
    if (code >= 30 && code <= 38) return (enum nsfb_key_code_e)row3[code - 30];
    if (code >= 44 && code <= 50) return (enum nsfb_key_code_e)row4[code - 44];
    if (code >= 59 && code <= 68) return (enum nsfb_key_code_e)(NSFB_KEY_F1 + (code - 59));
    switch (code) {
    case 1: return NSFB_KEY_ESCAPE;
    case 12: return NSFB_KEY_MINUS;
    case 13: return NSFB_KEY_EQUALS;
    case 14: return NSFB_KEY_BACKSPACE;
    case 15: return NSFB_KEY_TAB;
    case 26: return NSFB_KEY_LEFTBRACKET;
    case 27: return NSFB_KEY_RIGHTBRACKET;
    case 28: case 96: return NSFB_KEY_RETURN;
    case 29: return NSFB_KEY_LCTRL;
    case 97: return NSFB_KEY_RCTRL;
    case 39: return NSFB_KEY_SEMICOLON;
    case 40: return NSFB_KEY_QUOTE;
    case 41: return NSFB_KEY_BACKQUOTE;
    case 42: return NSFB_KEY_LSHIFT;
    case 54: return NSFB_KEY_RSHIFT;
    case 43: return NSFB_KEY_BACKSLASH;
    case 51: return NSFB_KEY_COMMA;
    case 52: return NSFB_KEY_PERIOD;
    case 53: return NSFB_KEY_SLASH;
    case 57: return NSFB_KEY_SPACE;
    case 102: return NSFB_KEY_HOME;
    case 107: return NSFB_KEY_END;
    case 103: return NSFB_KEY_UP;
    case 108: return NSFB_KEY_DOWN;
    case 105: return NSFB_KEY_LEFT;
    case 106: return NSFB_KEY_RIGHT;
    case 104: return NSFB_KEY_PAGEUP;
    case 109: return NSFB_KEY_PAGEDOWN;
    case 111: return NSFB_KEY_DELETE;
    default: return NSFB_KEY_UNKNOWN;
    }
}

/* A key of a USB keyboard: down (and repeats) and up go to NetSurf as they are; it keeps
 * count of Shift and Ctrl itself. */
static void keyboard_key(struct eros_state *st, unsigned code, int value)
{
    nsfb_event_t ev;
    enum nsfb_key_code_e k = typed_key(code);

    if (k == NSFB_KEY_UNKNOWN) {
        return;
    }
    ev.type = value == 0 ? NSFB_EVENT_KEY_UP : NSFB_EVENT_KEY_DOWN;
    ev.value.keycode = k;
    push(st, &ev);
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
    case 158: /* KEY_BACK: Rosie sends it for a mouse's middle and side buttons */
        push_key(st, NSFB_KEY_ESCAPE);
        break;
    case 116: /* KEY_POWER: sleep, once NetSurf has nothing more to show */
        st->want_sleep = true;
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
        if (d->keyboard && ie->code != 116) {
            keyboard_key(st, ie->code, ie->value);
        } else if (ie->value == 1) {
            device_key(st, ie->code);
        }
        break;
    case EV_MSC:
        if (ie->code == MSC_SOFT_KEY) {
            soft_key(st, ie->value);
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

/* Is the node a keyboard with letters (Rosie's rule: 20 of A to Z)? */
static bool is_keyboard(int fd, const char *name)
{
    unsigned long bits[(KEY_MAX + 8 * sizeof(unsigned long)) / (8 * sizeof(unsigned long))];
    /* evdev codes of the letters */
    static const unsigned char letters[] = { 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 30, 31, 32,
                                             33, 34, 35, 36, 37, 38, 44, 45, 46, 47, 48, 49, 50 };
    const char *sim = getenv("EROS_SIM_KEYBOARD"); /* tests: the node that plays a keyboard */
    unsigned i, n = 0;

    if (sim != NULL && strcmp(sim, name) == 0) {
        return true;
    }
    memset(bits, 0, sizeof bits);
    if (ioctl(fd, EVIOCGBIT(EV_KEY, sizeof bits), bits) < 0) {
        return false;
    }
    for (i = 0; i < sizeof letters; i++) {
        if (bits[letters[i] / (8 * sizeof(unsigned long))] >> (letters[i] % (8 * sizeof(unsigned long))) & 1) {
            n++;
        }
    }
    return n >= 20;
}

static void count_keyboards(struct eros_state *st)
{
    int i, n = 0;

    for (i = 0; i < st->ndev; i++) {
        if (st->dev[i].keyboard) {
            n++;
        }
    }
    eros_surface_keyboards = n;
}

/* Open the input nodes that are not open yet: all of them at the start, and what was
 * plugged in since (a keyboard; Rosie's FIFO for the mouse) on later calls. */
static void open_devices(struct eros_state *st)
{
    const char *dir = getenv("EROS_INPUT_DIR");
    DIR *dp;
    struct dirent *de;
    char path[512];

    st->scanned = time(NULL);
    if (dir == NULL || dir[0] == 0) {
        dir = "/dev/input";
    }
    dp = opendir(dir);
    if (dp == NULL) {
        return;
    }
    while ((de = readdir(dp)) != NULL && st->ndev < MAXDEV) {
        int fd, i, num;
        if (strncmp(de->d_name, "event", 5) != 0) {
            continue;
        }
        num = atoi(de->d_name + 5);
        for (i = 0; i < st->ndev; i++) {
            if (st->dev[i].num == num) {
                break;
            }
        }
        if (i < st->ndev) {
            continue;
        }
        snprintf(path, sizeof path, "%s/%s", dir, de->d_name);
        /* read and write: a FIFO (tests, Rosie's mouse) then never reports end of file */
        fd = open(path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
        if (fd < 0) {
            fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        }
        if (fd < 0) {
            continue;
        }
        memset(&st->dev[st->ndev], 0, sizeof st->dev[0]);
        st->dev[st->ndev].fd = fd;
        st->dev[st->ndev].num = num;
        st->dev[st->ndev].keyboard = is_keyboard(fd, de->d_name);
        st->ndev++;
    }
    closedir(dp);
    count_keyboards(st);
}

/* A node that was unplugged. */
static void drop_device(struct eros_state *st, int i)
{
    close(st->dev[i].fd);
    st->dev[i] = st->dev[st->ndev - 1];
    st->ndev--;
    count_keyboards(st);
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
        kb_tell(st);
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
    kb_tell(st);
}

/* ------------------------------------------------------------------ sleep */

static const char *env_or(const char *name, const char *def)
{
    const char *v = getenv(name);

    return v != NULL && v[0] != 0 ? v : def;
}

static bool read_small(const char *path, char *buf, size_t len)
{
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    ssize_t n;

    if (fd < 0) {
        return false;
    }
    n = read(fd, buf, len - 1);
    close(fd);
    if (n < 0) {
        return false;
    }
    buf[n] = 0;
    return true;
}

static bool write_small(const char *path, const char *text)
{
    int fd = open(path, O_WRONLY | O_CLOEXEC);
    ssize_t n;

    if (fd < 0) {
        return false;
    }
    n = write(fd, text, strlen(text));
    close(fd);
    return n == (ssize_t)strlen(text);
}

static bool has_word(const char *list, const char *word)
{
    size_t n = strlen(word);
    const char *p = list;

    while ((p = strstr(p, word)) != NULL) {
        bool starts = p == list || p[-1] == ' ' || p[-1] == '\n';
        bool ends = p[n] == 0 || p[n] == ' ' || p[n] == '\n';
        if (starts && ends) {
            return true;
        }
        p += n;
    }
    return false;
}

static void run_hook(const char *hook, const char *arg)
{
    pid_t pid;
    int status;

    if (access(hook, X_OK) != 0) {
        return;
    }
    pid = fork();
    if (pid == 0) {
        execl(hook, hook, arg, (char *)NULL);
        _exit(127);
    }
    if (pid > 0) {
        while (waitpid(pid, &status, 0) < 0 && errno == EINTR) {
        }
    }
}

/* The Power key: sleep the way Rosie and its apps do (rosie-platform, eros/power.rs).
 * Nothing new is drawn; the lights go off and come back; the screen is shown afresh
 * after the wake. Returns when the device has woken. */
static void go_to_sleep(struct eros_state *st, nsfb_t *nsfb)
{
    const char *state = env_or("EROS_POWER_STATE", "/sys/power/state");
    const char *mem_sleep = env_or("EROS_MEM_SLEEP", "/sys/power/mem_sleep");
    const char *lights = env_or("EROS_BACKLIGHT_DIR", "/sys/class/backlight");
    const char *hook = env_or("EROS_SLEEP_HOOK", "/usr/sbin/eros-sleep");
    char offered[128], sel[128], path[512];
    const char *word = NULL;
    struct { char path[512]; char value[32]; } saved[4];
    int nsaved = 0, i, tries;
    nsfb_bbox_t all = { 0, 0, nsfb->width, nsfb->height };
    DIR *dp;
    struct dirent *de;

    if (st->sim != NULL && getenv("EROS_POWER_STATE") == NULL) {
        return; /* the simulator has nothing to sleep, unless a test names a file */
    }
    if (!read_small(state, offered, sizeof offered)) {
        return;
    }
    if (has_word(offered, "freeze")) {
        word = "freeze";
    } else if (has_word(offered, "mem") && read_small(mem_sleep, sel, sizeof sel) &&
               strstr(sel, "[s2idle]") != NULL) {
        word = "mem";
    } else {
        return;
    }

    /* what is on its way to the panel gets there first */
    flush(st, nsfb);
    if (st->fb >= 0) {
        struct eros_wait wt = { EROS_WAIT_ALL, 2000 };
        ioctl(st->fb, EROS_IOC_WAIT, &wt);
    }
    sync();

    dp = opendir(lights);
    while (dp != NULL && (de = readdir(dp)) != NULL && nsaved < 4) {
        char v[32];
        if (de->d_name[0] == '.') {
            continue;
        }
        snprintf(path, sizeof path, "%s/%s/brightness", lights, de->d_name);
        if (!read_small(path, v, sizeof v) || atoi(v) == 0) {
            continue;
        }
        if (write_small(path, "0\n")) {
            snprintf(saved[nsaved].path, sizeof saved[0].path, "%s", path);
            snprintf(saved[nsaved].value, sizeof saved[0].value, "%d\n", atoi(v));
            nsaved++;
        }
    }
    if (dp != NULL) {
        closedir(dp);
    }

    /* the Wi-Fi card's driver hangs the resume: the hook unbinds it first */
    run_hook(hook, "pre");
    /* blocks until the wake; EBUSY: a driver refused, try again */
    for (tries = 0; tries < 4; tries++) {
        int fd = open(state, O_WRONLY | O_CLOEXEC);
        ssize_t n;
        if (fd < 0) {
            break;
        }
        n = write(fd, word, strlen(word));
        i = errno;
        close(fd);
        if (n >= 0 || i != EBUSY) {
            break;
        }
        usleep(300000);
    }
    run_hook(hook, "post");
    for (i = 0; i < nsaved; i++) {
        write_small(saved[i].path, saved[i].value);
    }

    /* The key that woke the device is not a second Power press, nor a tap. */
    usleep(300000);
    for (i = 0; i < st->ndev; i++) {
        struct input_event ie[32];
        while (read(st->dev[i].fd, ie, sizeof ie) > 0) {
        }
        st->dev[i].down = st->dev[i].was_down = false;
    }
    st->qlen = 0;
    st->want_sleep = false;
    /* one clean refresh of the whole screen */
    st->first = true;
    add_dirty(st, &all);
    flush(st, nsfb);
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
    {
        const char *kb = getenv("ROSIE_KEYBOARD");

        st->kb_top = -1;
        st->kb_tell = false;
        st->kb_fd = kb != NULL && kb[0] != 0 ? open(kb, O_WRONLY | O_APPEND | O_NONBLOCK | O_CLOEXEC) : -1;
        the_state = st;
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
    /* keeps the mark in the program */
    if (rosie_input_mark[0] == 0) {
        return -1;
    }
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
    if (st->kb_fd >= 0) {
        close(st->kb_fd);
    }
    if (the_state == st) {
        the_state = NULL;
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
    int gone[MAXDEV], ngone = 0;
    int i, n;

    if (st == NULL) {
        return false;
    }
    /* NetSurf has drawn what it wanted and now waits: show it. */
    flush(st, nsfb);
    if (pop(st, event)) {
        return true;
    }
    if (st->want_sleep) {
        st->want_sleep = false;
        go_to_sleep(st, nsfb);
    }
    /* what was plugged in since (a look every few seconds is enough) */
    if (time(NULL) - st->scanned >= 3) {
        open_devices(st);
    }
    for (i = 0; i < st->ndev; i++) {
        fds[i].fd = st->dev[i].fd;
        fds[i].events = POLLIN;
        fds[i].revents = 0;
    }
    /* never longer than the next look at the input folder */
    n = poll(fds, st->ndev, timeout < 0 || timeout > 3000 ? 3000 : timeout);
    if (n <= 0) {
        if (n == 0 && timeout != 0) {
            event->type = NSFB_EVENT_CONTROL;
            event->value.controlcode = NSFB_CONTROL_TIMEOUT;
            return true;
        }
        return false;
    }
    for (i = 0; i < st->ndev; i++) {
        struct input_event ie[32];
        ssize_t got;
        if ((fds[i].revents & (POLLERR | POLLHUP | POLLNVAL)) != 0 && (fds[i].revents & POLLIN) == 0) {
            gone[ngone++] = st->dev[i].num;
            continue;
        }
        if ((fds[i].revents & POLLIN) == 0) {
            continue;
        }
        while ((got = read(st->dev[i].fd, ie, sizeof ie)) > 0) {
            size_t k, cnt = (size_t)got / sizeof ie[0];
            for (k = 0; k < cnt; k++) {
                device_event(st, &st->dev[i], &ie[k]);
            }
        }
        if (got < 0 && errno == ENODEV) {
            gone[ngone++] = st->dev[i].num;
        }
    }
    while (ngone > 0) {
        ngone--;
        for (i = 0; i < st->ndev; i++) {
            if (st->dev[i].num == gone[ngone]) {
                drop_device(st, i);
                break;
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
    /* the rows of Rosie's keyboard (they reach the bottom) are not ours while it is there */
    if (st->kb_top >= 0 && b.y1 > st->kb_top) b.y1 = st->kb_top;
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
