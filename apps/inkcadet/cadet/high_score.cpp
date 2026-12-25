#include "pch.h"
#include "high_score.h"

#include "platform.h" // eros
#include "pb.h"
#include "score.h"
#include "translations.h"

std::vector<high_score_entry> high_score::ScoreQueue;
high_score_struct high_score::highscore_table[5];

void high_score::clear_table()
{
	for (auto& table : highscore_table)
	{
		table.Score = -999;
		table.Name[0] = 0;
	}
}

int high_score::get_score_position(int score)
{
	if (score <= 0)
		return -1;

	for (int position = 0; position < 5; position++)
	{
		if (highscore_table[position].Score < score)
			return position;
	}
	return -1;
}

void high_score::place_new_score_into(high_score_entry data)
{
	if (data.Position >= 0 && data.Position < 5)
	{
		for (int i = 4; i > data.Position; i--)
		{
			highscore_table[i] = highscore_table[i - 1];
		}

		data.Entry.Name[31] = 0;
		highscore_table[data.Position] = data.Entry;
	}
}

// eros: the app shows the table and asks for the name; the entries wait here for it.
void high_score::show_and_set_high_score_dialog(high_score_entry score)
{
	ScoreQueue.insert(ScoreQueue.begin(), score);
}

int high_score::take_new_score()
{
	while (!ScoreQueue.empty())
	{
		auto data = ScoreQueue.back();
		ScoreQueue.pop_back();
		data.Position = get_score_position(data.Entry.Score);
		if (data.Position >= 0)
		{
			place_new_score_into(data);
			return data.Position;
		}
	}
	return -1;
}
