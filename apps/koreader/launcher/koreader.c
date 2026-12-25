/* The KOReader app's launcher: the one static program of the package (app.toml `exec`).
 *
 * KOReader is built against glibc and loads its libraries at run time; eros has musl and
 * no glibc. The package therefore carries a glibc of its own (glibc/, from Debian), and
 * this program starts KOReader's programs through that glibc's loader, by path, so
 * nothing outside the app's folder is needed and nothing is installed into the system.
 *
 *   <app>/bin/koreader            this file; started by Rosie
 *   <app>/payload.tar.gz          the two folders below as the package brings them
 *   <app>/koreader/               upstream's tree and the eros overlay
 *   <app>/koreader/sdcv           this file again (see below)
 *   <app>/glibc/                  ld-linux-armhf.so.3, libc.so.6, ...
 *
 * Rosie's store takes no package of more than 64 MiB unpacked, and KOReader with its
 * fonts is 86: the package brings it packed. At the first start after an install or an
 * update (the payload is there) the launcher says so on the panel, unpacks it with the
 * system's gunzip and tar and removes the payload; an unpacking that was cut short starts over.
 *
 * As `koreader` it sets the environment, runs `luajit reader.lua` and runs it again for
 * as long as KOReader asks to be restarted (exit code 85). A book or folder Rosie wants
 * opened (ROSIE_OPEN) is given to the first run. SIGTERM is passed on to KOReader, which
 * saves and leaves (overlay: frontend/device/eros/input.lua).
 *
 * Under any other name it is a stand-in for one of upstream's own programs: KOReader
 * starts `./sdcv` (dictionary lookup) by name, and that file asks for /lib/ld-linux-armhf.so.3,
 * which is not there. The build renames the real program to `<name>.bin` and puts this
 * file in its place; it runs `<name>.bin` through the loader with the same arguments.
 *
 * EROS_KOREADER_LOADER=none runs the programs directly (a build for this computer,
 * apps/koreader/sim.sh). MIT licence, like the NetSurf app's eros.c. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#include "notice.h"

#define RESTART_CODE 85
#define MAX_ARGS 64

static volatile pid_t child = -1;

static void pass_on(int sig)
{
	if (child > 0) {
		kill(child, sig);
	}
}

static const char *base_name(const char *path)
{
	const char *s = strrchr(path, '/');
	return s ? s + 1 : path;
}

/* The folder this program is in. */
static int own_dir(char *out, size_t size)
{
	ssize_t n = readlink("/proc/self/exe", out, size - 1);
	char *s;

	if (n <= 0) {
		return -1;
	}
	out[n] = '\0';
	s = strrchr(out, '/');
	if (!s) {
		return -1;
	}
	*s = '\0';
	return 0;
}

static int is_dir(const char *path)
{
	struct stat st;
	return stat(path, &st) == 0 && S_ISDIR(st.st_mode);
}

/* argv for `program args...` in the KOReader folder `tree`, through the glibc loader in
 * `app`/glibc unless the loader is switched off. `args` ends with NULL. */
static char **command(const char *app, const char *tree, const char *program, char *const *args)
{
	static char loader[PATH_MAX + 32], libs[2 * PATH_MAX + 32], prog[PATH_MAX + NAME_MAX + 32];
	static char *argv[MAX_ARGS + 8];
	const char *how = getenv("EROS_KOREADER_LOADER");
	int n = 0;

	snprintf(prog, sizeof prog, "%s/%s", tree, program);
	if (!how || strcmp(how, "none") != 0) {
		snprintf(loader, sizeof loader, "%s/glibc/ld-linux-armhf.so.3", app);
		snprintf(libs, sizeof libs, "%s/libs:%s/glibc", tree, app);
		argv[n++] = loader;
		argv[n++] = "--library-path";
		argv[n++] = libs;
		argv[n++] = "--argv0";
		argv[n++] = prog;
	}
	argv[n++] = prog;
	while (*args && n < MAX_ARGS + 7) {
		argv[n++] = *args++;
	}
	argv[n] = NULL;
	return argv;
}

/* The stand-in: run `<own name>.bin` beside this file with the same arguments. */
static int stand_in(char **argv)
{
	char tree[PATH_MAX], app[PATH_MAX], program[256];
	char **cmd;
	char *s;

	if (own_dir(tree, sizeof tree) != 0) {
		fprintf(stderr, "koreader: cannot find my own folder\n");
		return 127;
	}
	snprintf(app, sizeof app, "%s", tree);
	s = strrchr(app, '/');
	if (s) {
		*s = '\0';
	}
	snprintf(program, sizeof program, "%.200s.bin", base_name(argv[0]));
	cmd = command(app, tree, program, argv + 1);
	execv(cmd[0], cmd);
	fprintf(stderr, "koreader: %s: %s\n", cmd[0], strerror(errno));
	return 127;
}

/* Runs a program of the system and waits for it. 0 when it ended with 0. */
static int run(char *const argv[])
{
	int status;
	pid_t pid = fork();

	if (pid < 0) {
		return -1;
	}
	if (pid == 0) {
		execvp(argv[0], argv);
		fprintf(stderr, "koreader: %s: %s\n", argv[0], strerror(errno));
		_exit(127);
	}
	while (waitpid(pid, &status, 0) < 0) {
		if (errno != EINTR) {
			return -1;
		}
	}
	return WIFEXITED(status) && WEXITSTATUS(status) == 0 ? 0 : -1;
}

/* `gunzip -c file | tar -xof - -C dir`. Two programs, because eros's tar (busybox without
 * FEATURE_SEAMLESS_GZ) has no -z. 0 when both ended with 0. */
static int untar(const char *file, const char *dir)
{
	char *gunzip[] = { "gunzip", "-c", (char *)file, NULL };
	/* -o: the books volume is FAT, where files cannot be given an owner. */
	char *tar[] = { "tar", "-xof", "-", "-C", (char *)dir, NULL };
	char **argv[2] = { gunzip, tar };
	pid_t pid[2];
	int p[2], i, status, bad = 0;

	if (pipe2(p, O_CLOEXEC) != 0) {
		return -1;
	}
	for (i = 0; i < 2; i++) {
		pid[i] = fork();
		if (pid[i] == 0) {
			/* gunzip writes into the pipe, tar reads from it. */
			dup2(p[1 - i], 1 - i);
			execvp(argv[i][0], argv[i]);
			fprintf(stderr, "koreader: %s: %s\n", argv[i][0], strerror(errno));
			_exit(127);
		}
	}
	close(p[0]);
	close(p[1]);
	for (i = 0; i < 2; i++) {
		if (pid[i] < 0) {
			bad = 1;
			continue;
		}
		while (waitpid(pid[i], &status, 0) < 0) {
			if (errno != EINTR) {
				return -1;
			}
		}
		if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
			bad = 1;
		}
	}
	return bad ? -1 : 0;
}

/* The eros e-ink driver's update call (driver/kernel/eros_eink_uapi.h in the eros
 * repository): _IOW('F', 0xe0, struct eros_update_req), GC16 is waveform 2. */
struct eros_update_req {
	unsigned int x, y, width, height, waveform, flags, marker, reserved;
};
#define EROS_IOC_UPDATE _IOW('F', 0xe0, struct eros_update_req)
#define PANEL_W 1200
#define PANEL_H 825

/* Puts the notice in the middle of the screen. The panel is 1200x825 bytes of grey and
 * held with its 825 side up: upright (x, y) is panel (y, 824 - x). Best effort: without
 * a screen the unpacking goes on unannounced. */
static void show_notice(void)
{
	const char *dev = getenv("EROS_FB_DEV");
	struct eros_update_req req;
	unsigned char *fb;
	int fd, x, y;
	/* Upright position of the notice's top left corner (the screen is 825x1200). */
	const int left = (PANEL_H - NOTICE_W) / 2, top = (PANEL_W - NOTICE_H) / 2;

	fd = open(dev && *dev ? dev : "/dev/fb0", O_RDWR | O_CLOEXEC);
	if (fd < 0) {
		return;
	}
	fb = mmap(NULL, PANEL_W * PANEL_H, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (fb == MAP_FAILED) {
		close(fd);
		return;
	}
	for (y = 0; y < NOTICE_H; y++) {
		for (x = 0; x < NOTICE_W; x++) {
			int level = (notice_bits[(y * NOTICE_W + x) / 4] >> (6 - 2 * (x % 4))) & 3;
			fb[(PANEL_H - 1 - (left + x)) * PANEL_W + top + y] = (unsigned char)(level * 85);
		}
	}
	memset(&req, 0, sizeof req);
	req.x = (unsigned int)top;
	req.y = (unsigned int)(PANEL_H - left - NOTICE_W);
	req.width = NOTICE_H;
	req.height = NOTICE_W;
	req.waveform = 2;
	ioctl(fd, EROS_IOC_UPDATE, &req);
	munmap(fb, PANEL_W * PANEL_H);
	close(fd);
}

/* Unpacks <app>/payload.tar.gz if it is there. 0: KOReader is in place. */
static int unpack(const char *app)
{
	char payload[PATH_MAX + 32], a[PATH_MAX + 32], b[PATH_MAX + 32];
	char *rm[] = { "rm", "-rf", a, b, NULL };

	snprintf(payload, sizeof payload, "%s/payload.tar.gz", app);
	if (access(payload, F_OK) != 0) {
		return 0;
	}
	fprintf(stderr, "koreader: first start: unpacking %s\n", payload);
	show_notice();
	/* What an unpacking that was cut short left behind. */
	snprintf(a, sizeof a, "%s/koreader", app);
	snprintf(b, sizeof b, "%s/glibc", app);
	if (run(rm) != 0 || untar(payload, app) != 0) {
		fprintf(stderr, "koreader: could not unpack %s (the lines above say why; is the storage full?)\n", payload);
		return -1;
	}
	sync();
	/* Only now: as long as the payload is there, the next start unpacks again. */
	if (unlink(payload) != 0) {
		fprintf(stderr, "koreader: %s: %s\n", payload, strerror(errno));
		return -1;
	}
	sync();
	return 0;
}

/* Rosie keeps the offset from UTC in seconds (eros/rosie/utc_offset under the books
 * root); the system itself runs on UTC. POSIX TZ counts the other way round. */
static void set_time_zone(const char *books)
{
	char path[PATH_MAX + 32], line[32], tz[64];
	FILE *f;
	long offset, a;

	if (getenv("TZ") || !books) {
		return;
	}
	snprintf(path, sizeof path, "%s/eros/rosie/utc_offset", books);
	f = fopen(path, "r");
	if (!f) {
		return;
	}
	if (fgets(line, sizeof line, f)) {
		offset = strtol(line, NULL, 10);
		if (offset > -86400 && offset < 86400) {
			a = labs(offset);
			snprintf(tz, sizeof tz, "<%c%02ld%02ld>%c%ld:%02ld:%02ld", offset < 0 ? '-' : '+', a / 3600, a / 60 % 60,
				 offset < 0 ? '+' : '-', a / 3600, a / 60 % 60, a % 60);
			setenv("TZ", tz, 1);
		}
	}
	fclose(f);
}

static void set_dir(const char *name, const char *root, const char *sub, int only_if_there)
{
	char path[2 * PATH_MAX];

	if (getenv(name) || !root) {
		return;
	}
	snprintf(path, sizeof path, "%s/%s", root, sub);
	if (!only_if_there || is_dir(path)) {
		setenv(name, path, 1);
	}
}

int main(int argc, char **argv)
{
	char bin[PATH_MAX], app[PATH_MAX], tree[PATH_MAX + 16];
	const char *env_app = getenv("ROSIE_APP_DIR");
	const char *data = getenv("ROSIE_APP_DATA");
	const char *books = getenv("ROSIE_BOOKS");
	const char *open = getenv("ROSIE_OPEN");
	struct sigaction sa;
	int first = 1;
	char *s;

	(void)argc;
	if (strcmp(base_name(argv[0]), "koreader") != 0) {
		return stand_in(argv);
	}

	if (env_app && *env_app) {
		snprintf(app, sizeof app, "%s", env_app);
	} else {
		if (own_dir(bin, sizeof bin) != 0) {
			fprintf(stderr, "koreader: cannot find my own folder\n");
			return 1;
		}
		snprintf(app, sizeof app, "%s", bin);
		s = strrchr(app, '/');
		if (s) {
			*s = '\0';
		}
	}
	if (unpack(app) != 0) {
		return 1;
	}
	snprintf(tree, sizeof tree, "%s/koreader", app);
	if (chdir(tree) != 0) {
		fprintf(stderr, "koreader: %s: %s\n", tree, strerror(errno));
		return 1;
	}

	/* Where files have modes (not on the device's FAT volume) the stand-in needs one. */
	chmod("sdcv", 0755);

	/* KOReader keeps everything it writes (settings, history, cache, its own plugins and
	 * patches) under KO_HOME: the app's data folder, which outlives an update. */
	if (data && *data) {
		setenv("KO_HOME", data, 0);
	}
	/* The device layer comes in here: LuaJIT runs this file before reader.lua. */
	setenv("LUA_INIT", "@eros/init.lua", 1);
	setenv("LC_ALL", "C", 1);
	setenv("TESSDATA_PREFIX", "data", 0);
	/* Fonts from Rosie's Fonts app and dictionaries from its Dictionaries app (StarDict). */
	set_dir("EXT_FONT_DIR", books, "fonts", 1);
	set_dir("STARDICT_DATA_DIR", books, "dictionaries", 0);
	set_time_zone(books);
	/* The system's own programs are musl: they must not be handed these libraries. */
	unsetenv("LD_LIBRARY_PATH");
	unsetenv("LD_PRELOAD");

	memset(&sa, 0, sizeof sa);
	sa.sa_handler = pass_on;
	sigaction(SIGTERM, &sa, NULL);
	sigaction(SIGINT, &sa, NULL);
	sigaction(SIGHUP, &sa, NULL);

	for (;;) {
		char *args[4];
		int status, n = 0;
		pid_t pid;

		args[n++] = "reader.lua";
		/* A link is not for a reader; a restart goes back to where KOReader was. */
		if (first && open && open[0] == '/') {
			args[n++] = (char *)open;
		}
		args[n] = NULL;
		first = 0;

		pid = fork();
		if (pid < 0) {
			fprintf(stderr, "koreader: fork: %s\n", strerror(errno));
			return 1;
		}
		if (pid == 0) {
			char **cmd = command(app, tree, "luajit", args);
			execv(cmd[0], cmd);
			fprintf(stderr, "koreader: %s: %s\n", cmd[0], strerror(errno));
			_exit(127);
		}
		child = pid;
		while (waitpid(pid, &status, 0) < 0) {
			if (errno != EINTR) {
				return 1;
			}
		}
		child = -1;
		if (WIFEXITED(status) && WEXITSTATUS(status) == RESTART_CODE) {
			continue;
		}
		if (WIFEXITED(status)) {
			return WEXITSTATUS(status);
		}
		/* Ended by the signal we passed on: that is a clean leave. */
		if (WIFSIGNALED(status) && (WTERMSIG(status) == SIGTERM || WTERMSIG(status) == SIGINT)) {
			return 0;
		}
		fprintf(stderr, "koreader: ended by signal %d\n", WIFSIGNALED(status) ? WTERMSIG(status) : 0);
		return 1;
	}
}
