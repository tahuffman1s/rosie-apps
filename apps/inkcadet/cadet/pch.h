// eros: the platform is the app (../src/engine.rs): no SDL, SDL_mixer or ImGui here.
#ifndef PCH_H
#define PCH_H

#include <cstdio>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <functional>
#include <type_traits> /*For control template*/
#include <iostream>
#include <vector>
#include <algorithm>
#include <cstring>
#include <string>
#include <map>
#include <unordered_map>
#include <initializer_list>

typedef char* LPSTR;
typedef const char* LPCSTR;

constexpr char PathSeparator = '/';

/*Use (void) to silent unused warnings.*/
#define assertm(exp, msg) assert(((void)msg, exp))

inline float RandFloat()
{
	return static_cast<float>(std::rand() / static_cast<double>(RAND_MAX));
}

template <typename T>
constexpr int Sign(T val)
{
	return (T(0) < val) - (val < T(0));
}

template <typename T>
const T& Clamp(const T& n, const T& lower, const T& upper)
{
	return std::max(lower, std::min(n, upper));
}

// eros: finds the file whatever the case of its name is (platform.cpp).
FILE* fopenu(const char* path, const char* opt);

constexpr float Pi = 3.14159265358979323846f;

#endif //PCH_H
