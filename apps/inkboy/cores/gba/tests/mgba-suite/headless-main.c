// Appended to mGBA suite's own main.c (its main renamed orig_main) by build.sh: runs
// every suite without a person at the keys, logging to logbuf.
int main(void) {
	irqInit();
	BG_PALETTE[0] = 0x7FFF;
	BG_PALETTE[16] = 0x7FFF;
	BG_PALETTE[17] = 0x1F;
	memcpy((u16*) VRAM, vramBase, sizeof(vramBase));
	REG_BG1CNT = CHAR_BASE(1) | SCREEN_BASE(1);
	REG_BG1VOFS = -4;
	REG_DISPCNT = MODE_0 | BG1_ON;
	irqEnable(IRQ_VBLANK);
	REG_RCNT = 0;
	int i;
	for (i = 0; i < 0x8000; ++i) {
		((u8*) SRAM)[i] = 0;
	}
	isMgba = 0;
	savprintf("SUITE");
	for (i = 0; i < (int) nSuites; ++i) {
		const struct TestSuite* s = suites[i];
		if (!s->run) {
			continue;
		}
		activeTestInfo.suiteId = i;
		s->run();
		savprintf("RESULT %s %u/%u", s->name, *s->passes, *s->totalResults);
	}
	savprintf("DONE");
	while (1) {
		VBlankIntrWait();
	}
}
