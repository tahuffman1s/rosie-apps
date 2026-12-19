// A town standing still, for the simulator's pictures of an Advance game (docs/screenshots).
// gen.py writes scene.h; built as ../main.c is, with ../crt0.s and ../link.ld.
#include "scene.h"
#define R16(a) (*(volatile unsigned short*)(a))
volatile unsigned counts[4];
void vblank_wait(void);
int main(void){
  volatile unsigned short *vram=(volatile unsigned short*)0x06000000;
  for(unsigned i=0;i<240*160;i++) vram[i]=scene[i];
  R16(0x04000000)=0x0403; R16(0x04000004)=8; R16(0x04000200)=1; R16(0x04000208)=1;
  for(;;) vblank_wait();
}
