// The picture's test programs (see tests/picture.rs). Built with arm-none-eabi-gcc -DMODE=0
// (game.gba: a usual game's screen), -DMODE=1 (random.gba: everything at random) or -DMODE=2
// (still.gba: the game's screen standing still)
// -mcpu=arm7tdmi -mthumb -mthumb-interwork -O2 -nostdlib -ffreestanding -T link.ld crt0.s
// main.c -lgcc, then objcopy -O binary.
typedef unsigned int u32; typedef unsigned short u16; typedef unsigned char u8;
#define R16(a) (*(volatile u16*)(a))
volatile u32 counts[4];
void vblank_wait(void);
static u32 rng = 2463534242u;
static inline u32 rnd(void){ rng ^= rng<<13; rng ^= rng>>17; rng ^= rng<<5; return rng; }
int main(void){
  volatile u16 *vram=(volatile u16*)0x06000000, *pal=(volatile u16*)0x05000000, *oam=(volatile u16*)0x07000000;
  for(u32 i=0;i<0xC000;i++){ u32 r=rnd(); vram[i]= (r&0x30000)? r : (r & ((r>>20)&0xFFFF)); }
  for(u32 i=0;i<512;i++) pal[i]=rnd();
  for(u32 i=0;i<512;i++) oam[i]=rnd();
  R16(0x04000004)=8; R16(0x04000200)=1; R16(0x04000208)=1;
#if MODE!=1
  /* a usual game: four tile backgrounds, objects, a blend */
  R16(0x04000000)=0x1F40;
  R16(0x04000008)=0x0800; R16(0x0400000A)=0x0905; R16(0x0400000C)=0x0A0A; R16(0x0400000E)=0x0B0F;
  R16(0x04000050)=0x3F41 & ~0x80; R16(0x04000052)=0x0808;
  for(u32 i=0;i<128;i++){ oam[i*4]=(rnd()%160)|((i&3)==0?0x400:0); oam[i*4+1]=(rnd()%240)|((rnd()&3)<<14); oam[i*4+2]=rnd()&0xFFFF; }
#endif
  u32 f=0;
  for(;;){
    vblank_wait(); f++;
#if MODE==2
    /* standing still: the same written again each picture */
    for(u32 b=0;b<4;b++){ R16(0x04000010+b*4)=b*9; R16(0x04000012+b*4)=b*5; }
    for(u32 i=0;i<128;i++) oam[i*4]=oam[i*4];
#elif MODE==0
    for(u32 b=0;b<4;b++){ R16(0x04000010+b*4)=f*(b+1); R16(0x04000012+b*4)=f>>b; }
    for(u32 i=0;i<16;i++){ u32 n=rnd()&127; oam[n*4]=(oam[n*4]&0xFF00)|(rnd()%160); }
#else
    /* everything, at random */
    for(u32 a=0;a<0x56;a+=2){ u32 r=rnd(); if(a==4) continue; if(a==0){ r&=~0x80; if((f&7)==0) r=(r&~7)|((f>>3)%6); } R16(0x04000000+a)=r; }
    R16(0x04000004)=8;
    if((f&3)==0){ R16(0x04000048)=0x3F3F; R16(0x0400004A)=0x3F3F; }
    if((f&15)<5){ R16(0x04000000)=R16(0x04000000)&0x1FFF; }
    for(u32 i=0;i<64;i++) oam[rnd()&511]=rnd();
    for(u32 i=0;i<128;i++) vram[rnd()%0xC000]=rnd();
    for(u32 i=0;i<8;i++) pal[rnd()&511]=rnd();
#endif
  }
}
