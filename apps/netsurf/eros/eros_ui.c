/*
 * Rosie's look for NetSurf's framebuffer front end on eros: the status bar, the line under
 * the page, the on-screen keyboard and the drawing they share.
 *
 * Copyright 2026 Travis Huffman
 * This file is part of the eros build of NetSurf and, like NetSurf, is licenced under the
 * GNU General Public License version 2 only.
 */

#include <limits.h>
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <time.h>
#include <dirent.h>
#include <errno.h>
#include <sys/stat.h>
#include <unistd.h>

#include <libnsfb.h>
#include <libnsfb_plot.h>
#include <libnsfb_plot_util.h>
#include <libnsfb_event.h>

#include "utils/log.h"
#include "utils/errors.h"
#include "netsurf/browser_window.h"
#include "netsurf/plotters.h"
#include "netsurf/download.h"
#include "desktop/download.h"

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "framebuffer/font.h"
#include "framebuffer/framebuffer.h"
#include "framebuffer/image_data.h"
#include "framebuffer/schedule.h"
#include "framebuffer/eros_ui.h"

#include "fbtk/widget.h"

#define px_to_pt(x) (((x) * 72) / FBTK_DPI)

/* ------------------------------------------------------------------ drawing */

static nsfb_t *the_nsfb;

static nsfb_colour_t mix(nsfb_colour_t a, nsfb_colour_t b, double t)
{
	int ca = a & 0xff, cb = b & 0xff; /* greys */
	int c = (int)(ca * t + cb * (1.0 - t) + 0.5);

	return 0xFF000000 | (c << 16) | (c << 8) | c;
}

void eros_rrect(nsfb_t *nsfb, const nsfb_bbox_t *box, int r, nsfb_colour_t fill, nsfb_colour_t bg)
{
	nsfb_bbox_t b;
	int w = box->x1 - box->x0, h = box->y1 - box->y0;
	int x, y;

	if (w <= 0 || h <= 0) {
		return;
	}
	if (r * 2 > w) r = w / 2;
	if (r * 2 > h) r = h / 2;

	b = *box;
	b.y0 += r;
	b.y1 -= r;
	nsfb_plot_rectangle_fill(nsfb, &b, fill);
	b = *box;
	b.x0 += r;
	b.x1 -= r;
	b.y1 = box->y0 + r;
	nsfb_plot_rectangle_fill(nsfb, &b, fill);
	b.y0 = box->y1 - r;
	b.y1 = box->y1;
	nsfb_plot_rectangle_fill(nsfb, &b, fill);

	/* the corners, a pixel at a time: how much of it is inside the circle */
	for (y = 0; y < r; y++) {
		for (x = 0; x < r; x++) {
			double dx = r - x - 0.5, dy = r - y - 0.5;
			double cover = r + 0.5 - sqrt(dx * dx + dy * dy);
			nsfb_colour_t c;

			if (cover <= 0.0) {
				c = bg;
			} else if (cover >= 1.0) {
				c = fill;
			} else {
				c = mix(fill, bg, cover);
			}
			nsfb_plot_point(nsfb, box->x0 + x, box->y0 + y, c);
			nsfb_plot_point(nsfb, box->x1 - 1 - x, box->y0 + y, c);
			nsfb_plot_point(nsfb, box->x0 + x, box->y1 - 1 - y, c);
			nsfb_plot_point(nsfb, box->x1 - 1 - x, box->y1 - 1 - y, c);
		}
	}
}

void eros_rframe(nsfb_t *nsfb, const nsfb_bbox_t *box, int r, int line, nsfb_colour_t ink, nsfb_colour_t paper)
{
	nsfb_bbox_t b;
	int ri = r - line;
	int x, y;

	b = *box;
	nsfb_plot_rectangle_fill(nsfb, &b, paper);
	/* the straight parts of the frame */
	b.x0 = box->x0 + r;
	b.x1 = box->x1 - r;
	b.y1 = box->y0 + line;
	nsfb_plot_rectangle_fill(nsfb, &b, ink);
	b.y1 = box->y1;
	b.y0 = box->y1 - line;
	nsfb_plot_rectangle_fill(nsfb, &b, ink);
	b.y0 = box->y0 + r;
	b.y1 = box->y1 - r;
	b.x0 = box->x0;
	b.x1 = box->x0 + line;
	nsfb_plot_rectangle_fill(nsfb, &b, ink);
	b.x1 = box->x1;
	b.x0 = box->x1 - line;
	nsfb_plot_rectangle_fill(nsfb, &b, ink);

	/* the corners: a ring between two circles about the same centre */
	for (y = 0; y < r; y++) {
		for (x = 0; x < r; x++) {
			double dx = r - x - 0.5, dy = r - y - 0.5;
			double d = sqrt(dx * dx + dy * dy);
			double outer = r + 0.5 - d, inner = ri + 0.5 - d;
			nsfb_colour_t c;

			if (outer < 0.0) outer = 0.0;
			if (outer > 1.0) outer = 1.0;
			if (inner < 0.0) inner = 0.0;
			if (inner > 1.0) inner = 1.0;
			c = mix(ink, paper, outer - inner);
			nsfb_plot_point(nsfb, box->x0 + x, box->y0 + y, c);
			nsfb_plot_point(nsfb, box->x1 - 1 - x, box->y0 + y, c);
			nsfb_plot_point(nsfb, box->x0 + x, box->y1 - 1 - y, c);
			nsfb_plot_point(nsfb, box->x1 - 1 - x, box->y1 - 1 - y, c);
		}
	}
}

static void ui_font(plot_font_style_t *fs, int px, nsfb_colour_t fg, nsfb_colour_t bg)
{
	fs->family = PLOT_FONT_FAMILY_FANTASY; /* the build puts Inter there */
	fs->size = px_to_pt(px * PLOT_STYLE_SCALE);
	fs->weight = 400;
	fs->flags = FONTF_NONE;
	fs->background = bg & 0xFFFFFF;
	fs->foreground = fg & 0xFFFFFF;
}

static int text_width(const char *text, int px)
{
	plot_font_style_t fs;
	int w = 0;

	ui_font(&fs, px, EROS_INK, EROS_PAPER);
	fb_font_width(&fs, text, strlen(text), &w);
	return w;
}

void eros_text(const char *text, int x, int y, int px, int align, nsfb_colour_t fg, nsfb_colour_t bg)
{
	plot_font_style_t fs;
	struct redraw_context ctx = {
		.interactive = true,
		.background_images = true,
		.plot = &fb_plotters
	};

	ui_font(&fs, px, fg, bg);
	if (align != 0) {
		int w = 0;
		fb_font_width(&fs, text, strlen(text), &w);
		x -= align == 1 ? w / 2 : w;
	}
	ctx.plot->text(&ctx, &fs, x, y, text, strlen(text));
}

static void icon(nsfb_t *nsfb, struct fbtk_bitmap *bm, int cx, int cy)
{
	nsfb_bbox_t loc;

	loc.x0 = cx - bm->width / 2;
	loc.y0 = cy - bm->height / 2;
	loc.x1 = loc.x0 + bm->width;
	loc.y1 = loc.y0 + bm->height;
	nsfb_plot_bitmap(nsfb, &loc, (nsfb_colour_t *)bm->pixdata, bm->width, bm->height, bm->width, !bm->opaque);
}

/* ------------------------------------------------------------------ status bar */

struct statusbar {
	fbtk_widget_t *widget;
	char time[16];
	int battery; /* percent, -1: none */
	bool charging;
	bool wifi;
};

static bool read_line(const char *path, char *buf, size_t len)
{
	FILE *f = fopen(path, "r");
	size_t n;

	if (f == NULL) {
		return false;
	}
	n = fread(buf, 1, len - 1, f);
	fclose(f);
	buf[n] = 0;
	while (n > 0 && (buf[n - 1] == '\n' || buf[n - 1] == ' ' || buf[n - 1] == '\r')) {
		buf[--n] = 0;
	}
	return true;
}

static const char *env_or(const char *name, const char *def)
{
	const char *v = getenv(name);

	return (v != NULL && v[0] != 0) ? v : def;
}

/* What Rosie's own status bar reads: its clock offset and 12/24 h choice
 * (<data root>/eros/rosie), the battery and the Wi-Fi interface in sysfs. */
static void statusbar_read(struct statusbar *sb)
{
	char path[PATH_MAX], buf[64];
	const char *root = env_or("EROS_DATA_ROOT", "/mnt/ext1");
	const char *sys = env_or("EROS_SYS_ROOT", "");
	const char *supply = getenv("EROS_POWER_SUPPLY_DIR");
	char supply_dir[PATH_MAX];
	long offset = 0;
	bool h12 = false;
	time_t now;
	struct tm tm;
	DIR *d;

	snprintf(path, sizeof path, "%s/eros/rosie/utc_offset", root);
	if (read_line(path, buf, sizeof buf)) {
		offset = strtol(buf, NULL, 10);
	}
	snprintf(path, sizeof path, "%s/eros/rosie/time_format", root);
	if (read_line(path, buf, sizeof buf)) {
		h12 = strcmp(buf, "12") == 0;
	}
	now = time(NULL) + offset;
	gmtime_r(&now, &tm);
	if (h12) {
		int h = tm.tm_hour % 12;
		snprintf(sb->time, sizeof sb->time, "%d:%02d %s", h == 0 ? 12 : h, tm.tm_min, tm.tm_hour < 12 ? "AM" : "PM");
	} else {
		snprintf(sb->time, sizeof sb->time, "%d:%02d", tm.tm_hour, tm.tm_min);
	}

	sb->battery = -1;
	sb->charging = false;
	if (supply != NULL && supply[0] != 0) {
		snprintf(supply_dir, sizeof supply_dir, "%s", supply);
	} else {
		snprintf(supply_dir, sizeof supply_dir, "%s/sys/class/power_supply", sys);
	}
	d = opendir(supply_dir);
	if (d != NULL) {
		struct dirent *de;
		while ((de = readdir(d)) != NULL && sb->battery < 0) {
			if (de->d_name[0] == '.') {
				continue;
			}
			snprintf(path, sizeof path, "%s/%s/type", supply_dir, de->d_name);
			if (!read_line(path, buf, sizeof buf) || strcmp(buf, "Battery") != 0) {
				continue;
			}
			snprintf(path, sizeof path, "%s/%s/capacity", supply_dir, de->d_name);
			if (read_line(path, buf, sizeof buf)) {
				long p = strtol(buf, NULL, 10);
				sb->battery = p < 0 ? 0 : p > 100 ? 100 : (int)p;
				snprintf(path, sizeof path, "%s/%s/status", supply_dir, de->d_name);
				sb->charging = read_line(path, buf, sizeof buf) && strcmp(buf, "Charging") == 0;
			}
		}
		closedir(d);
	}

	snprintf(path, sizeof path, "%s/sys/class/net/%s/operstate", sys, env_or("EROS_WIFI_IFACE", "wlan0"));
	sb->wifi = read_line(path, buf, sizeof buf) && strcmp(buf, "up") == 0;
}

static int statusbar_redraw(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	struct statusbar *sb = cbi->context;
	nsfb_t *nsfb = fbtk_get_nsfb(widget);
	nsfb_bbox_t bbox, r;
	int x, mid, base;
	char pct[8];

	fbtk_get_bbox(widget, &bbox);
	nsfb_claim(nsfb, &bbox);
	nsfb_plot_rectangle_fill(nsfb, &bbox, EROS_PAPER);
	mid = (bbox.y0 + bbox.y1) / 2;
	base = mid + 7;

	eros_text(sb->time, (bbox.x0 + bbox.x1) / 2, base, 20, 1, EROS_INK, EROS_PAPER);

	x = bbox.x1 - 40;
	if (sb->battery >= 0) {
		int bw = 24, bh = 13, fill;

		snprintf(pct, sizeof pct, "%d%%", sb->battery);
		x -= text_width(pct, 20);
		eros_text(pct, x, base, 20, 0, EROS_INK, EROS_PAPER);
		x -= 7;
		/* the battery: a nub, an outline and what is left in it */
		r.x0 = x - 2;
		r.x1 = x;
		r.y0 = mid - 3;
		r.y1 = mid + 3;
		nsfb_plot_rectangle_fill(nsfb, &r, EROS_INK);
		x -= 2;
		r.x0 = x - bw;
		r.x1 = x;
		r.y0 = mid - bh / 2 - 1;
		r.y1 = r.y0 + bh;
		eros_rrect(nsfb, &r, 3, EROS_INK, EROS_PAPER);
		r.x0 += 2;
		r.x1 -= 2;
		r.y0 += 2;
		r.y1 -= 2;
		nsfb_plot_rectangle_fill(nsfb, &r, EROS_PAPER);
		fill = ((bw - 6) * sb->battery + 50) / 100;
		r.x0 += 1;
		r.y0 += 1;
		r.y1 -= 1;
		r.x1 = r.x0 + fill;
		if (fill > 0) {
			nsfb_plot_rectangle_fill(nsfb, &r, EROS_INK);
		}
		x -= bw + 14;
	}
	if (sb->wifi) {
		icon(nsfb, &eros_wifi, x - eros_wifi.width / 2, mid);
	}

	nsfb_update(nsfb, &bbox);
	return 0;
}

static void statusbar_tick(void *p)
{
	struct statusbar *sb = p;
	struct statusbar was = *sb;

	statusbar_read(sb);
	if (strcmp(was.time, sb->time) != 0 || was.battery != sb->battery || was.wifi != sb->wifi) {
		fbtk_request_redraw(sb->widget);
	}
	framebuffer_schedule(15000, statusbar_tick, sb);
}

fbtk_widget_t *eros_statusbar_create(fbtk_widget_t *parent, int y)
{
	struct statusbar *sb = calloc(1, sizeof *sb);

	if (sb == NULL) {
		return NULL;
	}
	statusbar_read(sb);
	sb->widget = fbtk_create_user(parent, 0, y, 0, EROS_STATUS_H, sb);
	fbtk_set_handler(sb->widget, FBTK_CBT_REDRAW, statusbar_redraw, sb);
	framebuffer_schedule(15000, statusbar_tick, sb);
	return sb->widget;
}

/* ------------------------------------------------------------------ the line under the page */

struct bottom {
	char status[256];
	char page[32];
	char notice[256]; /* shown in place of the status */
	char open[PATH_MAX]; /* a tap on the notice opens this in Rosie's reader */
};

static int bottom_redraw(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	struct bottom *bt = cbi->context;
	nsfb_t *nsfb = fbtk_get_nsfb(widget);
	nsfb_bbox_t bbox, r;
	struct rect clip;
	struct redraw_context ctx = {
		.interactive = true,
		.background_images = true,
		.plot = &fb_plotters
	};
	int base, pw;

	fbtk_get_bbox(widget, &bbox);
	nsfb_claim(nsfb, &bbox);
	nsfb_plot_rectangle_fill(nsfb, &bbox, EROS_PAPER);
	r = bbox;
	r.y1 = r.y0 + 1;
	nsfb_plot_rectangle_fill(nsfb, &r, EROS_LINE);
	base = (bbox.y0 + bbox.y1) / 2 + 7;

	pw = text_width(bt->page, 19);
	eros_text(bt->page, bbox.x1 - 16, base, 19, 2, EROS_INK, EROS_PAPER);

	clip.x0 = bbox.x0 + 16;
	clip.y0 = bbox.y0 + 1;
	clip.x1 = bbox.x1 - 16 - pw - 24;
	clip.y1 = bbox.y1;
	if (clip.x1 > clip.x0 && (bt->status[0] != 0 || bt->notice[0] != 0)) {
		ctx.plot->clip(&ctx, &clip);
		if (bt->notice[0] != 0) {
			eros_text(bt->notice, bbox.x0 + 16, base, 19, 0, EROS_INK, EROS_PAPER);
		} else {
			eros_text(bt->status, bbox.x0 + 16, base, 19, 0, EROS_INK_2, EROS_PAPER);
		}
		clip.x0 = bbox.x0;
		clip.y0 = bbox.y0;
		clip.x1 = bbox.x1;
		clip.y1 = bbox.y1;
		ctx.plot->clip(&ctx, &clip);
	}

	nsfb_update(nsfb, &bbox);
	return 0;
}

/* A tap on "Saved ... Tap here to read it": Rosie opens the book once the browser has
 * left (docs/apps.md, "Open in reader": `open = "<path>"` in the file ROSIE_REQUEST names). */
static int bottom_click(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	struct bottom *bt = cbi->context;
	const char *req = getenv("ROSIE_REQUEST");
	FILE *f;
	const char *c;

	if (cbi->event->type != NSFB_EVENT_KEY_UP || bt->open[0] == 0) {
		return 0;
	}
	if (req == NULL || req[0] == 0) {
		return 0;
	}
	f = fopen(req, "w");
	if (f == NULL) {
		return 0;
	}
	fputs("open = \"", f);
	for (c = bt->open; *c != 0; c++) {
		if (*c == '"' || *c == '\\') {
			fputc('\\', f);
		}
		fputc(*c, f);
	}
	fputs("\"\n", f);
	fclose(f);
	eros_quit();
	return 1;
}

fbtk_widget_t *eros_bottom_create(fbtk_widget_t *parent, int y)
{
	struct bottom *bt = calloc(1, sizeof *bt);
	fbtk_widget_t *w;

	if (bt == NULL) {
		return NULL;
	}
	w = fbtk_create_user(parent, 0, y, 0, EROS_BOTTOM_H, bt);
	fbtk_set_handler(w, FBTK_CBT_REDRAW, bottom_redraw, bt);
	fbtk_set_handler(w, FBTK_CBT_CLICK, bottom_click, bt);
	return w;
}

void eros_bottom_notice(fbtk_widget_t *bottom, const char *text, const char *open)
{
	struct bottom *bt = bottom != NULL ? fbtk_get_userpw(bottom) : NULL;

	if (bt == NULL) {
		return;
	}
	if (text == NULL) {
		text = "";
	}
	if (open == NULL) {
		open = "";
	}
	if (strncmp(bt->notice, text, sizeof bt->notice - 1) == 0 && strcmp(bt->open, open) == 0) {
		return;
	}
	snprintf(bt->notice, sizeof bt->notice, "%s", text);
	snprintf(bt->open, sizeof bt->open, "%s", open);
	fbtk_request_redraw(bottom);
}

void eros_bottom_status(fbtk_widget_t *bottom, const char *text)
{
	struct bottom *bt = fbtk_get_userpw(bottom);

	if (bt == NULL) {
		return;
	}
	if (text == NULL) {
		text = "";
	}
	if (strncmp(bt->status, text, sizeof bt->status - 1) == 0) {
		return;
	}
	snprintf(bt->status, sizeof bt->status, "%s", text);
	fbtk_request_redraw(bottom);
}

void eros_bottom_page(fbtk_widget_t *bottom, int page, int pages)
{
	struct bottom *bt = fbtk_get_userpw(bottom);
	char now[32];

	if (bt == NULL) {
		return;
	}
	if (pages <= 1) {
		now[0] = 0;
	} else {
		snprintf(now, sizeof now, "%d / %d", page, pages);
	}
	if (strcmp(now, bt->page) == 0) {
		return;
	}
	snprintf(bt->page, sizeof bt->page, "%s", now);
	fbtk_request_redraw(bottom);
}

/* libnsfb's eros surface: how many USB keyboards are attached */
extern int eros_surface_keyboards;

/* ------------------------------------------------------------------ bookmarks */

#define BM_MAX 60

static struct { char *url; char *title; } bm[BM_MAX];
static int bm_n = -1; /* -1: not read yet */
static char start_url[PATH_MAX + 16];

static const char *data_dir(void)
{
	const char *d = getenv("ROSIE_APP_DATA");

	return d != NULL && d[0] != 0 ? d : NULL;
}

static void bm_load(void)
{
	char path[PATH_MAX], line[2400];
	FILE *f;

	if (bm_n >= 0) {
		return;
	}
	bm_n = 0;
	if (data_dir() == NULL) {
		return;
	}
	snprintf(path, sizeof path, "%s/bookmarks.tsv", data_dir());
	f = fopen(path, "r");
	if (f == NULL) {
		return;
	}
	while (bm_n < BM_MAX && fgets(line, sizeof line, f) != NULL) {
		char *tab;

		line[strcspn(line, "\r\n")] = 0;
		tab = strchr(line, '\t');
		if (line[0] == 0 || tab == NULL) {
			continue;
		}
		*tab = 0;
		bm[bm_n].url = strdup(line);
		bm[bm_n].title = strdup(tab + 1);
		if (bm[bm_n].url != NULL && bm[bm_n].title != NULL) {
			bm_n++;
		}
	}
	fclose(f);
}

static void bm_save(void)
{
	char path[PATH_MAX], tmp[PATH_MAX + 8];
	FILE *f;
	int i;

	if (data_dir() == NULL) {
		return;
	}
	snprintf(path, sizeof path, "%s/bookmarks.tsv", data_dir());
	snprintf(tmp, sizeof tmp, "%s.new", path);
	f = fopen(tmp, "w");
	if (f == NULL) {
		return;
	}
	for (i = 0; i < bm_n; i++) {
		fprintf(f, "%s\t%s\n", bm[i].url, bm[i].title);
	}
	if (fclose(f) == 0) {
		rename(tmp, path);
	}
}

static int bm_find(const char *url)
{
	int i;

	bm_load();
	for (i = 0; i < bm_n; i++) {
		if (strcmp(bm[i].url, url) == 0) {
			return i;
		}
	}
	return -1;
}

static void html_put(FILE *f, const char *text)
{
	for (; *text != 0; text++) {
		switch (*text) {
		case '&': fputs("&amp;", f); break;
		case '<': fputs("&lt;", f); break;
		case '>': fputs("&gt;", f); break;
		case '"': fputs("&quot;", f); break;
		default: fputc(*text, f); break;
		}
	}
}

/* The start page: the app's res/start.html with the bookmarks where its mark is, written
 * to the data folder. Without a data folder, the page as it is. */
static void start_write(void)
{
	static const char mark[] = "<!--bookmarks-->";
	const char *dir = getenv("ROSIE_APP_DIR");
	char src[PATH_MAX], dst[PATH_MAX], *page, *at;
	FILE *f;
	long len;
	int i;

	start_url[0] = 0;
	if (dir == NULL || dir[0] == 0) {
		return;
	}
	snprintf(src, sizeof src, "%s/res/start.html", dir);
	snprintf(start_url, sizeof start_url, "file://%s", src);
	if (data_dir() == NULL) {
		return;
	}
	f = fopen(src, "r");
	if (f == NULL) {
		return;
	}
	fseek(f, 0, SEEK_END);
	len = ftell(f);
	rewind(f);
	page = len > 0 ? malloc((size_t)len + 1) : NULL;
	if (page == NULL || fread(page, 1, (size_t)len, f) != (size_t)len) {
		free(page);
		fclose(f);
		return;
	}
	page[len] = 0;
	fclose(f);
	at = strstr(page, mark);
	snprintf(dst, sizeof dst, "%s/start.html", data_dir());
	f = at != NULL ? fopen(dst, "w") : NULL;
	if (f == NULL) {
		free(page);
		return;
	}
	fwrite(page, 1, (size_t)(at - page), f);
	bm_load();
	fputs("<h2>Bookmarks</h2>\n", f);
	if (bm_n == 0) {
		fputs("<p class=\"note\">None yet. The star in the bar above keeps the page "
		      "you are on here; the star again takes it away.</p>\n", f);
	} else {
		fputs("<ul>\n", f);
		for (i = 0; i < bm_n; i++) {
			fputs("<li><a href=\"", f);
			html_put(f, bm[i].url);
			fputs("\">", f);
			html_put(f, bm[i].title[0] != 0 ? bm[i].title : bm[i].url);
			fputs("</a><span>", f);
			html_put(f, bm[i].url);
			fputs("</span></li>\n", f);
		}
		fputs("</ul>\n", f);
	}
	fputs(at + sizeof mark - 1, f);
	free(page);
	if (fclose(f) == 0) {
		snprintf(start_url, sizeof start_url, "file://%s", dst);
	}
}

const char *eros_start_url(void)
{
	start_write();
	return start_url[0] != 0 ? start_url : NULL;
}

bool eros_is_start(const char *url)
{
	const char *dir = getenv("ROSIE_APP_DIR");
	const char *tail;
	size_t n;

	if (url == NULL || strncmp(url, "file://", 7) != 0) {
		return false;
	}
	url += 7;
	n = strlen(url);
	if (n < 11 || strcmp(url + n - 11, "/start.html") != 0) {
		return false;
	}
	if (data_dir() != NULL && strncmp(url, data_dir(), strlen(data_dir())) == 0 &&
	    strcmp(url + strlen(data_dir()), "/start.html") == 0) {
		return true;
	}
	tail = dir != NULL && strncmp(url, dir, strlen(dir)) == 0 ? url + strlen(dir) : NULL;
	return tail != NULL && strcmp(tail, "/res/start.html") == 0;
}

bool eros_bookmarked(const char *url)
{
	return url != NULL && bm_find(url) >= 0;
}

/* Pages of the web can be kept: not the start page, not NetSurf's own (errors, about:). */
bool eros_can_bookmark(const char *url)
{
	return url != NULL && strchr(url, '\t') == NULL &&
	       (strncmp(url, "http://", 7) == 0 || strncmp(url, "https://", 8) == 0);
}

/* Keep the page, or let it go if it is kept. Returns whether it is kept now. */
bool eros_bookmark_toggle(const char *url, const char *title)
{
	int i;
	char *t, *c;

	if (!eros_can_bookmark(url)) {
		return false;
	}

	i = bm_find(url);
	if (i >= 0) {
		free(bm[i].url);
		free(bm[i].title);
		for (; i < bm_n - 1; i++) {
			bm[i] = bm[i + 1];
		}
		bm_n--;
		bm_save();
		return false;
	}
	if (bm_n >= BM_MAX) {
		return false;
	}
	t = strdup(title != NULL && title[0] != 0 ? title : url);
	bm[bm_n].url = strdup(url);
	if (t == NULL || bm[bm_n].url == NULL) {
		free(t);
		free(bm[bm_n].url);
		return false;
	}
	for (c = t; *c != 0; c++) {
		if (*c == '\t' || *c == '\n' || *c == '\r') {
			*c = ' ';
		}
	}
	bm[bm_n].title = t;
	bm_n++;
	bm_save();
	return true;
}

/* ------------------------------------------------------------------ downloads */

/* What is not a page is saved: into "Downloads" in the books folder, where Rosie's library
 * finds it. A finished book can be opened from the line under the page. */
struct gui_download_window {
	struct gui_window *gw;
	FILE *f;
	char name[200];
	char path[PATH_MAX];
	char part[PATH_MAX + 8];
	unsigned long long got, total;
	time_t shown;
};

static fbtk_widget_t *dl_line(struct gui_download_window *dw)
{
	struct gui_window *gw;

	/* the window may have gone: only one still in the list is used */
	for (gw = window_list; gw != NULL; gw = gw->next) {
		if (gw == dw->gw) {
			return gw->status;
		}
	}
	return window_list != NULL ? window_list->status : NULL;
}

static bool is_book(const char *name)
{
	static const char *const ext[] = { "epub", "pdf", "cbz", "fb2", "fbz", "mobi", "azw3", "cbr",
					   "txt", "rtf", "docx", "odt", "djvu", NULL };
	const char *dot = strrchr(name, '.');
	int i;

	if (dot == NULL) {
		return false;
	}
	for (i = 0; ext[i] != NULL; i++) {
		if (strcasecmp(dot + 1, ext[i]) == 0) {
			return true;
		}
	}
	return false;
}

static struct gui_download_window *
dl_create(struct download_context *ctx, struct gui_window *parent)
{
	struct gui_download_window *dw = calloc(1, sizeof *dw);
	const char *books = getenv("ROSIE_BOOKS");
	const char *name = download_context_get_filename(ctx);
	char dir[PATH_MAX], stem[200], msg[256];
	const char *ext;
	char *c;
	int n;

	if (dw == NULL) {
		return NULL;
	}
	dw->gw = parent;
	dw->total = download_context_get_total_length(ctx);
	snprintf(dw->name, sizeof dw->name, "%s", name != NULL && name[0] != 0 ? name : "download");
	for (c = dw->name; *c != 0; c++) {
		if (*c == '/' || *c == '\\' || *c == '"' || (unsigned char)*c < 32) {
			*c = '_';
		}
	}
	if (dw->name[0] == '.') {
		dw->name[0] = '_';
	}

	if (books != NULL && books[0] != 0) {
		snprintf(dir, sizeof dir, "%s/Downloads", books);
	} else if (data_dir() != NULL) {
		snprintf(dir, sizeof dir, "%s/downloads", data_dir());
	} else {
		snprintf(dir, sizeof dir, "/tmp");
	}
	mkdir(dir, 0755);

	/* never over a file that is there: "name (2).epub" */
	snprintf(stem, sizeof stem, "%s", dw->name);
	c = strrchr(stem, '.');
	ext = c != NULL && c != stem ? dw->name + (c - stem) : "";
	if (ext[0] != 0) {
		*c = 0;
	}
	snprintf(dw->path, sizeof dw->path, "%s/%s", dir, dw->name);
	for (n = 2; n < 100 && access(dw->path, F_OK) == 0; n++) {
		snprintf(dw->path, sizeof dw->path, "%s/%s (%d)%s", dir, stem, n, ext);
	}
	snprintf(dw->part, sizeof dw->part, "%s.part", dw->path);
	dw->f = fopen(dw->part, "wb");
	if (dw->f == NULL) {
		snprintf(msg, sizeof msg, "Cannot save %s: %s", dw->name, strerror(errno));
		eros_bottom_notice(dl_line(dw), msg, NULL);
		free(dw);
		return NULL;
	}
	snprintf(msg, sizeof msg, "Downloading %s", dw->name);
	eros_bottom_notice(dl_line(dw), msg, NULL);
	dw->shown = time(NULL);
	return dw;
}

static nserror dl_data(struct gui_download_window *dw, const char *data, unsigned int size)
{
	char msg[256];
	time_t now = time(NULL);

	if (fwrite(data, 1, size, dw->f) != size) {
		return NSERROR_SAVE_FAILED;
	}
	dw->got += size;
	/* the panel is slow: a word on how far it is every few seconds, no more */
	if (now - dw->shown >= 3) {
		dw->shown = now;
		if (dw->total > 0) {
			snprintf(msg, sizeof msg, "Downloading %s: %d%%", dw->name,
				 (int)(dw->got * 100 / dw->total));
		} else {
			snprintf(msg, sizeof msg, "Downloading %s: %.1f MB", dw->name,
				 (double)dw->got / (1024 * 1024));
		}
		eros_bottom_notice(dl_line(dw), msg, NULL);
	}
	return NSERROR_OK;
}

static void dl_error(struct gui_download_window *dw, const char *error_msg)
{
	char msg[256];

	fclose(dw->f);
	unlink(dw->part);
	snprintf(msg, sizeof msg, "Download failed: %s (%s)", dw->name,
		 error_msg != NULL ? error_msg : "no reason given");
	eros_bottom_notice(dl_line(dw), msg, NULL);
	free(dw);
}

static void dl_done(struct gui_download_window *dw)
{
	char msg[256];
	bool ok = fclose(dw->f) == 0 && rename(dw->part, dw->path) == 0;
	const char *slash = strrchr(dw->path, '/');

	if (!ok) {
		unlink(dw->part);
		snprintf(msg, sizeof msg, "Could not save %s: %s", dw->name, strerror(errno));
		eros_bottom_notice(dl_line(dw), msg, NULL);
	} else if (is_book(dw->path) && getenv("ROSIE_REQUEST") != NULL) {
		snprintf(msg, sizeof msg, "Saved %s. Tap here to read it.", slash + 1);
		eros_bottom_notice(dl_line(dw), msg, dw->path);
	} else {
		snprintf(msg, sizeof msg, "Saved to Downloads: %s", slash + 1);
		eros_bottom_notice(dl_line(dw), msg, NULL);
	}
	free(dw);
}

static struct gui_download_table download_table = {
	.create = dl_create,
	.data = dl_data,
	.error = dl_error,
	.done = dl_done,
};

struct gui_download_table *eros_download_table = &download_table;

/* ------------------------------------------------------------------ keyboard */

/* The keyboard is Rosie's own, drawn by Rosie over this program (eros.c, "keyboard"): here
 * is only the room it takes, a blank strip over the bottom of the page, and when it is asked
 * for. Where Rosie offers none (ROSIE_KEYBOARD unset or not to be opened: a Rosie that could
 * not make its FIFO, an older Rosie, the simulator) this program draws a keyboard of its own
 * in that strip, laid out like Rosie's, as the apps made with Rosie's SDK do. */

/* libnsfb's eros surface */
extern bool eros_surface_has_keyboard(void);
extern int eros_surface_keyboard_height(void);
extern void eros_surface_keyboard(int top);
extern void (*eros_surface_keyboard_hidden)(void);

/* The keyboard of its own (as crates/rosie-ui's keyboard): five rows, light keys for what is
 * typed, dark keys for what acts. */
#define KB_MARGIN 8
#define KB_GAP 8
#define KB_PITCH 78
#define KB_ROWS 5
#define KB_H (KB_MARGIN + KB_ROWS * KB_PITCH)
#define KB_RADIUS 12

enum { K_CHAR, K_SHIFT, K_SYM, K_HIDE, K_LEFT, K_SPACE, K_RIGHT, K_BKSP, K_ENTER };

struct key {
	int kind;
	char ch;      /* K_CHAR */
	nsfb_bbox_t box; /* within the keyboard */
};

static const char *const letters[4] = { "1234567890", "qwertyuiop", "asdfghjkl", "\001zxcvbnm,." };
static const char *const symbols[4] = { "1234567890", "@#$%&*-+()", "!\"':;/?_=", "~\\|<>[]^,." };
/* the last row: kind and width in key units */
static const struct { int kind; double units; } last_row[] = {
	{ K_SYM, 1.4 }, { K_HIDE, 1.0 }, { K_LEFT, 1.0 }, { K_SPACE, 3.0 }, { K_RIGHT, 1.0 }, { K_BKSP, 1.4 }, { K_ENTER, 1.4 },
};

static struct {
	fbtk_widget_t *window;
	fbtk_widget_t *keys_widget; /* the keyboard of its own; NULL: Rosie's */
	bool mapped;
	int top;
	bool shift;
	bool sym;
	struct key keys[48];
	int nkeys;
	void (*on_hide)(void);
} kb;

static void kb_layout(int width)
{
	const char *const *rows = kb.sym ? symbols : letters;
	double inner = width - 2 * KB_MARGIN + KB_GAP;
	int r, i, n = 0;

	for (r = 0; r < 4; r++) {
		int count = strlen(rows[r]);
		double pitch = inner / count;

		for (i = 0; i < count; i++) {
			struct key *k = &kb.keys[n++];

			k->kind = rows[r][i] == '\001' ? K_SHIFT : K_CHAR;
			k->ch = rows[r][i];
			k->box.x0 = KB_MARGIN + (int)(i * pitch + 0.5);
			k->box.x1 = KB_MARGIN + (int)((i + 1) * pitch + 0.5) - KB_GAP;
			k->box.y0 = KB_MARGIN + r * KB_PITCH;
			k->box.y1 = k->box.y0 + KB_PITCH - KB_GAP;
		}
	}
	{
		double total = 0, at = 0, pitch;
		int count = sizeof last_row / sizeof last_row[0];

		for (i = 0; i < count; i++) {
			total += last_row[i].units;
		}
		pitch = inner / total;
		for (i = 0; i < count; i++) {
			struct key *k = &kb.keys[n++];

			k->kind = last_row[i].kind;
			k->ch = 0;
			k->box.x0 = KB_MARGIN + (int)(at * pitch + 0.5);
			at += last_row[i].units;
			k->box.x1 = KB_MARGIN + (int)(at * pitch + 0.5) - KB_GAP;
			k->box.y0 = KB_MARGIN + 4 * KB_PITCH;
			k->box.y1 = k->box.y0 + KB_PITCH - KB_GAP;
		}
	}
	kb.nkeys = n;
}

static char shown_char(char c)
{
	if (kb.shift && !kb.sym && c >= 'a' && c <= 'z') {
		return c - 'a' + 'A';
	}
	return c;
}

static int kb_redraw(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	nsfb_t *nsfb = fbtk_get_nsfb(widget);
	nsfb_bbox_t bbox;
	int i;

	fbtk_get_bbox(widget, &bbox);
	kb_layout(bbox.x1 - bbox.x0);
	nsfb_claim(nsfb, &bbox);
	nsfb_plot_rectangle_fill(nsfb, &bbox, EROS_PAPER);

	for (i = 0; i < kb.nkeys; i++) {
		const struct key *k = &kb.keys[i];
		nsfb_bbox_t b;
		bool light = k->kind == K_CHAR || k->kind == K_SPACE || (k->kind == K_SHIFT && kb.shift);
		nsfb_colour_t face = light ? EROS_FILL : EROS_INK;
		int cx, cy;
		char label[2];

		b.x0 = bbox.x0 + k->box.x0;
		b.x1 = bbox.x0 + k->box.x1;
		b.y0 = bbox.y0 + k->box.y0;
		b.y1 = bbox.y0 + k->box.y1;
		cx = (b.x0 + b.x1) / 2;
		cy = (b.y0 + b.y1) / 2;
		eros_rrect(nsfb, &b, KB_RADIUS, face, EROS_PAPER);

		switch (k->kind) {
		case K_CHAR:
			label[0] = shown_char(k->ch);
			label[1] = 0;
			eros_text(label, cx, cy + 10, 30, 1, EROS_INK, EROS_FILL);
			break;
		case K_SPACE:
			b.x0 = cx - 40;
			b.x1 = cx + 40;
			b.y0 = cy;
			b.y1 = cy + 2;
			nsfb_plot_rectangle_fill(nsfb, &b, EROS_INK_2);
			break;
		case K_SYM:
			eros_text(kb.sym ? "ABC" : "?123", cx, cy + 8, 24, 1, EROS_PAPER, EROS_INK);
			break;
		case K_SHIFT:
			icon(nsfb, kb.shift ? &eros_kb_shift_on : &eros_kb_shift, cx, cy);
			break;
		case K_HIDE:
			icon(nsfb, &eros_kb_hide, cx, cy);
			break;
		case K_LEFT:
			icon(nsfb, &eros_kb_left, cx, cy);
			break;
		case K_RIGHT:
			icon(nsfb, &eros_kb_right, cx, cy);
			break;
		case K_BKSP:
			icon(nsfb, &eros_kb_bksp, cx, cy);
			break;
		case K_ENTER:
			icon(nsfb, &eros_kb_enter, cx, cy);
			break;
		}
	}

	nsfb_update(nsfb, &bbox);
	return 0;
}

static void send_code(fbtk_widget_t *widget, int code, bool shift)
{
	nsfb_event_t ev;

	if (shift) {
		ev.type = NSFB_EVENT_KEY_DOWN;
		ev.value.keycode = NSFB_KEY_LSHIFT;
		fbtk_input(widget, &ev);
	}
	ev.type = NSFB_EVENT_KEY_DOWN;
	ev.value.keycode = code;
	fbtk_input(widget, &ev);
	ev.type = NSFB_EVENT_KEY_UP;
	fbtk_input(widget, &ev);
	if (shift) {
		ev.type = NSFB_EVENT_KEY_UP;
		ev.value.keycode = NSFB_KEY_LSHIFT;
		fbtk_input(widget, &ev);
	}
}

/* NetSurf takes key codes of a US keyboard: find the key, and whether Shift, for a character */
static void send_char(fbtk_widget_t *widget, char c)
{
	int code;

	for (code = 0; code < 130; code++) {
		if (fbtk_keycode_to_ucs4(code, FBTK_MOD_CLEAR) == c) {
			send_code(widget, code, false);
			return;
		}
	}
	for (code = 0; code < 130; code++) {
		if (fbtk_keycode_to_ucs4(code, FBTK_MOD_LSHIFT) == c) {
			send_code(widget, code, true);
			return;
		}
	}
}

static int kb_click(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	int i;

	if (cbi->event->type != NSFB_EVENT_KEY_DOWN || cbi->event->value.keycode != NSFB_KEY_MOUSE_1) {
		return 0;
	}
	for (i = 0; i < kb.nkeys; i++) {
		const struct key *k = &kb.keys[i];

		/* the gaps belong to the key left of and above them */
		if (cbi->x < k->box.x0 - KB_GAP / 2 || cbi->x >= k->box.x1 + KB_GAP / 2 ||
		    cbi->y < k->box.y0 - KB_GAP / 2 || cbi->y >= k->box.y1 + KB_GAP / 2) {
			continue;
		}
		switch (k->kind) {
		case K_CHAR:
			send_char(widget, shown_char(k->ch));
			if (kb.shift) {
				kb.shift = false;
				fbtk_request_redraw(widget);
			}
			break;
		case K_SHIFT:
			kb.shift = !kb.shift;
			fbtk_request_redraw(widget);
			break;
		case K_SYM:
			kb.sym = !kb.sym;
			kb.shift = false;
			fbtk_request_redraw(widget);
			break;
		case K_HIDE:
			unmap_osk();
			break;
		case K_LEFT:
			send_code(widget, NSFB_KEY_LEFT, false);
			break;
		case K_RIGHT:
			send_code(widget, NSFB_KEY_RIGHT, false);
			break;
		case K_SPACE:
			send_code(widget, NSFB_KEY_SPACE, false);
			break;
		case K_BKSP:
			send_code(widget, NSFB_KEY_BACKSPACE, false);
			break;
		case K_ENTER:
			send_code(widget, NSFB_KEY_RETURN, false);
			break;
		}
		return 1;
	}
	return 1;
}

/* exported function documented in fbtk.h */
void fbtk_enable_oskb(fbtk_widget_t *fbtk)
{
	fbtk_widget_t *root = fbtk_get_root_widget(fbtk);
	bool rosie = eros_surface_has_keyboard();
	int h = rosie ? eros_surface_keyboard_height() : KB_H;

	the_nsfb = fbtk_get_nsfb(root);
	kb.top = fbtk_get_height(root) - h;
	kb.window = fbtk_create_window(root, 0, kb.top, 0, h, EROS_PAPER);
	if (rosie) {
		/* the keyboard's own key that puts it away */
		eros_surface_keyboard_hidden = unmap_osk;
	} else {
		fprintf(stderr, "netsurf: Rosie offers no keyboard here (ROSIE_KEYBOARD), using its own\n");
		kb.keys_widget = fbtk_create_user(kb.window, 0, 0, 0, 0, NULL);
		fbtk_set_handler(kb.keys_widget, FBTK_CBT_REDRAW, kb_redraw, NULL);
		fbtk_set_handler(kb.keys_widget, FBTK_CBT_CLICK, kb_click, NULL);
		kb_layout(fbtk_get_width(root));
	}
}

/* exported function documented in fbtk.h */
void map_osk(void)
{
	/* a USB keyboard is attached (the eros surface counts them): type on that */
	if (eros_surface_keyboards > 0) {
		return;
	}
	if (kb.window == NULL || kb.mapped) {
		return;
	}
	kb.mapped = true;
	kb.shift = false;
	kb.sym = false;
	fbtk_set_zorder(kb.window, INT_MIN);
	fbtk_set_mapping(kb.window, true);
	if (kb.keys_widget == NULL) {
		/* from here on the rows are Rosie's */
		eros_surface_keyboard(kb.top);
	}
}

void unmap_osk(void)
{
	if (kb.window == NULL || !kb.mapped) {
		return;
	}
	kb.mapped = false;
	if (kb.keys_widget == NULL) {
		/* the rows are ours again, and what was under them is drawn anew */
		eros_surface_keyboard(-1);
	}
	fbtk_set_mapping(kb.window, false);
	if (kb.on_hide != NULL) {
		kb.on_hide();
	}
}

bool eros_osk_mapped(void)
{
	return kb.mapped;
}

int eros_osk_height(void)
{
	return kb.window != NULL ? fbtk_get_height(kb.window) : eros_surface_keyboard_height();
}

void eros_osk_on_hide(void (*cb)(void))
{
	kb.on_hide = cb;
}
