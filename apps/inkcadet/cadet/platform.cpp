// eros: see platform.h.
#include "pch.h"
#include "platform.h"

#include <dirent.h>
#include <strings.h>
#include <sys/stat.h>

bool winmain::single_step = false;
int options::Players = 1;

const resolution_info fullscrn::resolution_array[3] =
{
	{640, 480, 600, 416},
	{800, 600, 752, 520},
	{1024, 768, 960, 666},
};

// The path as it is on the disk, each part found whatever its case. False: no such file.
static bool resolve(std::string& path, int depth)
{
	struct stat st{};
	if (stat(path.c_str(), &st) == 0)
		return true;
	auto slash = path.rfind('/');
	// Only the file and the folder it is in (SOUND/) come from the game's data.
	if (slash == std::string::npos || slash == 0 || depth > 1)
		return false;
	auto dir = path.substr(0, slash);
	const auto name = path.substr(slash + 1);
	if (!resolve(dir, depth + 1))
		return false;
	auto handle = opendir(dir.c_str());
	if (!handle)
		return false;
	bool found = false;
	while (auto entry = readdir(handle))
	{
		if (strcasecmp(entry->d_name, name.c_str()) == 0)
		{
			path = dir + "/" + entry->d_name;
			found = true;
			break;
		}
	}
	closedir(handle);
	return found;
}

FILE* fopenu(const char* path, const char* opt)
{
	std::string real = path;
	return resolve(real, 0) ? fopen(real.c_str(), opt) : nullptr;
}
