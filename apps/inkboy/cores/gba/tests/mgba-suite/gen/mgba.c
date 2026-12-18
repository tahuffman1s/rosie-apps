#include <gba_types.h>
#include <stdbool.h>
#include <mgba.h>
void mgba_printf(int level, const char* ptr, ...) { (void) level; (void) ptr; }
bool mgba_open(void) { return false; }
void mgba_close(void) {}
bool mgba_console_open(void) { return false; }
