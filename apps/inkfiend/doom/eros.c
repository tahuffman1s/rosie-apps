/*
 * eros glue: what the app (src/engine.rs) needs from the engine that doomgeneric's
 * interface does not give. GPL-2.0-or-later, like the engine.
 */
#include <stdio.h>
#include <string.h>

#include "doomkeys.h"
#include "doomtype.h"
#include "doomstat.h"
#include "m_controls.h"
#include "i_video.h"
#include "w_wad.h"
#include "z_zone.h"
#include "d_event.h"

extern int usegamma;

static char config_dir[1024] = "";

/* Where the game keeps its settings and saves: a folder ending in '/'. */
void eros_set_config_dir(const char *dir)
{
    snprintf(config_dir, sizeof(config_dir), "%s", dir);
}

char *eros_config_dir(void)
{
    return strdup(config_dir[0] ? config_dir : ".");
}

/* The game's base palette (PLAYPAL's first 768 bytes), or 0 when no WAD is loaded yet. */
int eros_base_palette(unsigned char *out)
{
    int lump = W_CheckNumForName("PLAYPAL");
    if (lump < 0)
        return 0;
    memcpy(out, W_CacheLumpNum(lump, PU_CACHE), 768);
    return 1;
}

/* The picture Doom drew last: SCREENWIDTH x SCREENHEIGHT palette indices. */
const unsigned char *eros_screen(void)
{
    return I_VideoBuffer;
}

/* The keys the on-screen controls send. Called once the configuration is loaded. */
void eros_controls(void)
{
    key_right = KEY_RIGHTARROW;
    key_left = KEY_LEFTARROW;
    key_up = KEY_UPARROW;
    key_down = KEY_DOWNARROW;
    key_strafeleft = ',';
    key_straferight = '.';
    key_fire = KEY_RCTRL;
    key_use = ' ';
    key_strafe = KEY_RALT;
    key_speed = KEY_RSHIFT;
    key_prevweapon = '[';
    key_nextweapon = ']';
    key_menu_confirm = KEY_ENTER;
    key_map_toggle = KEY_TAB;
}

/* Whether a menu, a message or the automap is up (the app shows menu keys then). */
int eros_in_menu(void)
{
    extern boolean menuactive;
    return menuactive ? 1 : 0;
}

int eros_gamestate(void)
{
    return (int)gamestate;
}
