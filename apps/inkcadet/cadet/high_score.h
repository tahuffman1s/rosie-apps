#pragma once

struct high_score_struct
{
	char Name[32];
	int Score;
};

struct high_score_entry
{	
	high_score_struct Entry;
	int Position;
};


class high_score
{
public:
	static high_score_struct highscore_table[5];

	static int get_score_position(int score);	

	static void show_and_set_high_score_dialog(high_score_entry score);
	static int take_new_score(); // eros: puts the next new score in the table; its place or -1
	static void clear_table();
private:
	static std::vector<high_score_entry> ScoreQueue;

	static void place_new_score_into(high_score_entry data);
};
