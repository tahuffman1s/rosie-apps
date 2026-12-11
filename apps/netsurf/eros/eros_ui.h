/*
 * Rosie's look for NetSurf's framebuffer front end on eros: the status bar, the line under
 * the page, the on-screen keyboard and the drawing they share.
 *
 * Copyright 2026 Travis Huffman
 * This file is part of the eros build of NetSurf and, like NetSurf, is licenced under the
 * GNU General Public License version 2 only.
 */

#ifndef EROS_UI_H
#define EROS_UI_H

#include <stdbool.h>
#include <libnsfb.h>
#include "framebuffer/fbtk.h"

/* Rosie's greys (crates/rosie-ui/src/theme.rs), as libnsfb colours */
#define EROS_PAPER 0xFFFFFFFF
#define EROS_INK 0xFF000000
#define EROS_INK_2 0xFF444444
#define EROS_LINE 0xFFAAAAAA
#define EROS_FILL 0xFFDDDDDD

#define EROS_STATUS_H 40  /* Rosie's status bar */
#define EROS_TOOLBAR_H 72 /* 56 px targets and 8 px around them */
#define EROS_BOTTOM_H 40
#define EROS_TEXT_PX 25 /* 12 pt on the 150 dpi panel: Rosie's body text */

/** Filled rectangle with round, smoothed corners on a plain background. */
void eros_rrect(nsfb_t *nsfb, const nsfb_bbox_t *box, int radius, nsfb_colour_t fill, nsfb_colour_t bg);

/** A round-cornered frame `line` thick, paper inside and around. */
void eros_rframe(nsfb_t *nsfb, const nsfb_bbox_t *box, int radius, int line, nsfb_colour_t ink, nsfb_colour_t paper);

/** Text in the interface font. align: 0 left of x, 1 centred on x, 2 right of x; y is the baseline. */
void eros_text(const char *text, int x, int y, int px, int align, nsfb_colour_t fg, nsfb_colour_t bg);

/** Time, Wi-Fi and battery, as Rosie's apps show them. */
fbtk_widget_t *eros_statusbar_create(fbtk_widget_t *parent, int y);

/** The line under the page: what NetSurf says on the left, "page of pages" on the right. */
fbtk_widget_t *eros_bottom_create(fbtk_widget_t *parent, int y);
void eros_bottom_status(fbtk_widget_t *bottom, const char *text);
/* A notice in place of the status (a download's progress, its end); with `open`, a tap on
 * the line leaves the browser and has Rosie open that file in its reader. NULL text: none. */
void eros_bottom_notice(fbtk_widget_t *bottom, const char *text, const char *open);

/* Bookmarks, kept in the app's data folder and listed on the start page. */
bool eros_bookmarked(const char *url);
bool eros_can_bookmark(const char *url);
bool eros_bookmark_toggle(const char *url, const char *title);
/* The start page's address (written afresh with the bookmarks), NULL outside Rosie. */
const char *eros_start_url(void);
bool eros_is_start(const char *url);

/* Downloads: into the books folder. */
extern struct gui_download_table *eros_download_table;

/* gui.c: leave the browser. */
void eros_quit(void);

void eros_bottom_page(fbtk_widget_t *bottom, int page, int pages);

/** The keyboard (fbtk_enable_oskb and map_osk of fbtk.h are here too). */
void unmap_osk(void);
bool eros_osk_mapped(void);
int eros_osk_height(void);
/** called after the keyboard was put away */
void eros_osk_on_hide(void (*cb)(void));

#endif
