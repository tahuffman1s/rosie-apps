// eros: what the app (../src/engine.rs) asks of the engine.
#include "pch.h"
#include "platform.h"

#include "high_score.h"
#include "nudge.h"
#include "pb.h"
#include "render.h"
#include "TPinballTable.h"
#include "TPlunger.h"
#include "TTextBox.h"

// A data file that lacks something the engine counts on ends in an exception; none may leave
// here. After one the table is broken and is left alone until it is stopped.
static bool broken = false;

template <typename F>
static void guarded(F f)
{
	if (broken || !pb::MainTable)
		return;
	try
	{
		f();
	}
	catch (const std::exception& e)
	{
		fprintf(stderr, "engine: %s\n", e.what());
		broken = true;
	}
}

extern "C" {

void cadet_stop()
{
	if (pb::MainTable)
		pb::uninit();
	winmain::single_step = false;
	broken = false;
}

// Load `file` of the folder `dir` (ending in '/'). kind: 0 the Windows game's PINBALL.DAT, 1
// Full Tilt's CADET.DAT, 2 its DEMO.DAT. Returns 0, or 1 when the file is not this table.
int cadet_start(const char* dir, const char* file, int kind, unsigned seed)
{
	cadet_stop();
	std::srand(seed);
	pb::BasePath = dir;
	pb::DatFileName = file;
	pb::FullTiltMode = kind != 0;
	pb::FullTiltDemoMode = kind == 2;
	pb::time_now = pb::time_next = pb::time_ticks_remainder = 0;
	try
	{
		if (pb::init())
			return 1;
		const auto table = pb::MainTable;
		if (!pb::InfoTextBox || !pb::MissTextBox || !table->Plunger || !table->Drain ||
			!table->FlipperL || !table->FlipperR || !table->CurScoreStruct)
			return 1;
		pb::reset_table();
		pb::firsttime_setup();
	}
	catch (const std::exception& e)
	{
		fprintf(stderr, "engine: %s\n", e.what());
		return 1;
	}
	return 0;
}

// Run `steps` updates of `ms` each; the picture is drawn once, after the last.
void cadet_run(int steps, float ms)
{
	guarded([&]
	{
		for (int i = 1; i <= steps && !winmain::single_step; i++)
			pb::frame(ms, i == steps);
	});
}

const uint32_t* cadet_screen(int* width, int* height)
{
	*width = render::vscreen->Width;
	*height = render::vscreen->Height;
	return reinterpret_cast<const uint32_t*>(render::vscreen->BmpBufPtr1);
}

// What was drawn since this was last asked: columns from..to of each of the 416 rows.
void cadet_drawn(row_span* rows)
{
	std::copy(std::begin(render::drawn), std::end(render::drawn), rows);
	std::fill(std::begin(render::drawn), std::end(render::drawn), row_span{});
}

void cadet_input(int binding, int down)
{
	guarded([&]
	{
		if (down)
			pb::InputDown(static_cast<GameBindings>(binding));
		else
			pb::InputUp(static_cast<GameBindings>(binding));
	});
}

// The plunger held `part` (0 to 1) of the way down; cadet_input lets it go.
void cadet_pull(float part)
{
	guarded([&] { pb::PullPlunger(part); });
}

// How far down the plunger is, 0 to 1, whoever pulls it.
float cadet_pulled()
{
	const auto plunger = pb::MainTable ? pb::MainTable->Plunger : nullptr;
	return plunger ? Clamp(plunger->Boost / plunger->MaxPullback, 0.0f, 1.0f) : 0.0f;
}

void cadet_char(int key)
{
	guarded([&] { pb::InputChar(static_cast<char>(key)); });
}

void cadet_new_game(int players)
{
	guarded([&]
	{
		if (winmain::single_step)
			pb::pause_continue();
		options::Players = Clamp(players, 1, 4);
		pb::replay_level(false);
	});
}

void cadet_demo()
{
	guarded([&]
	{
		if (winmain::single_step)
			pb::pause_continue();
		pb::toggle_demo();
	});
}

void cadet_launch()
{
	guarded([&]
	{
		if (pb::game_mode == GameModes::InGame && !winmain::single_step && !pb::is_demo())
			pb::launch_ball();
	});
}

void cadet_pause()
{
	guarded([&] { pb::pause_continue(); });
}

// Bit 0: a game is on (not over); bit 1: paused; bit 2: the demo plays; bit 3: broken.
int cadet_state()
{
	return (pb::game_mode == GameModes::InGame ? 1 : 0) | (winmain::single_step ? 2 : 0) |
		(pb::is_demo() ? 4 : 0) | (broken ? 8 : 0);
}

// The text in a box (0: the info box, 1: the mission box), or null; `rect` gets the box's
// place on the picture (x, y, width, height).
const char* cadet_text(int which, int* rect)
{
	auto box = which ? pb::MissTextBox : pb::InfoTextBox;
	rect[0] = box->OffsetX;
	rect[1] = box->OffsetY;
	rect[2] = box->Width;
	rect[3] = box->Height;
	return box->CurrentMessage ? box->CurrentMessage->Text : nullptr;
}

// The table's part of the picture (it starts at 0, 0; the side panel is right of it), and the
// boxes on the panel that nothing may be cut through: score, ball, player, info, mission.
void cadet_layout(int* table_width, int* rects)
{
	const auto table = pb::MainTable;
	*table_width = table->Width;
	const scoreStruct* scores[3] = {table->CurScoreStruct, table->ScoreBallcount, table->ScorePlayerNumber1};
	for (int i = 0; i < 3; i++)
	{
		rects[i * 4] = scores[i] ? scores[i]->OffsetX : 0;
		rects[i * 4 + 1] = scores[i] ? scores[i]->OffsetY : 0;
		rects[i * 4 + 2] = scores[i] ? scores[i]->Width : 0;
		rects[i * 4 + 3] = scores[i] ? scores[i]->Height : 0;
	}
	cadet_text(0, rects + 12);
	cadet_text(1, rects + 16);
}

// Put the next new score of a game that ended into the table: its place, or -1.
int cadet_new_score()
{
	return high_score::take_new_score();
}

int cadet_get_score(int place, char* name32)
{
	const auto& entry = high_score::highscore_table[place];
	memcpy(name32, entry.Name, sizeof entry.Name);
	return entry.Score;
}

void cadet_set_score(int place, const char* name, int score)
{
	auto& entry = high_score::highscore_table[place];
	snprintf(entry.Name, sizeof entry.Name, "%s", name);
	entry.Score = score;
}

void cadet_clear_scores()
{
	high_score::clear_table();
}

}
