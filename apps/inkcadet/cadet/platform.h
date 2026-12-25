#pragma once
// eros: what is left of the PC program around the engine (winmain, options, fullscrn, Sound
// and midi). The app gives the engine its settings and input through eros.cpp. The reader
// has no speaker, so sounds only have their durations, which the light shows go by.

class TPinballComponent;

enum class GameBindings
{
	Min = 0,
	LeftFlipper = 0,
	RightFlipper,
	Plunger,
	LeftTableBump,
	RightTableBump,
	BottomTableBump,
	Max
};

struct winmain
{
	static bool single_step;
};

struct options
{
	static int Players;
};

struct resolution_info
{
	int16_t ScreenWidth;
	int16_t ScreenHeight;
	int16_t TableWidth;
	int16_t TableHeight;
};

struct fullscrn
{
	static const resolution_info resolution_array[3];
	// Full Tilt has two larger pictures as well; the reader's panel is made for the first.
	static constexpr int GetResolution() { return 0; }
};

enum class MidiTracks
{
	None,
	Track1,
	Track2,
	Track3
};

struct midi
{
	static bool play_track(MidiTracks, bool) { return false; }
};
