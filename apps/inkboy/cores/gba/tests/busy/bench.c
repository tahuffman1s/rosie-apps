// A busy, game-like loop for comparing the recompiler with the interpreter. Built with
// arm-none-eabi-gcc -mcpu=arm7tdmi -mthumb -mthumb-interwork -O2 -nostdlib -ffreestanding
// -T link.ld crt0.s bench.c -lgcc, then objcopy -O binary to busy.gba.
typedef unsigned int u32; typedef unsigned short u16; typedef int s32; typedef unsigned char u8;
#define REG_DISPCNT (*(volatile u16*)0x04000000)
#define VRAM ((volatile u16*)0x06000000)
#define OAM ((volatile u32*)0x07000000)
#define RESULT (*(volatile u32*)0x0203FFF0)
#define DONE (*(volatile u32*)0x0203FFF4)
struct Ent { s32 x, y, dx, dy; u16 tile, flags; };
static struct Ent ents[96];
static u32 shadow_oam[256];
static u16 map[32*32];
static u32 rng = 12345;
static u32 rnd(void){ rng = rng*1103515245u + 12345u; return rng>>16; }
__attribute__((section(".iwram"), target("arm"), noinline))
u32 mix_iwram(const u32 *src, int n, u32 acc){ for(int i=0;i<n;i++){ acc = (acc ^ src[i]) * 16777619u; acc += acc>>13; } return acc; }
static s32 isqrt(u32 v){ u32 r=0,b=1u<<30; while(b>v) b>>=2; while(b){ if(v>=r+b){v-=r+b;r=(r>>1)+b;}else r>>=1; b>>=2;} return r; }
static void update(void){
  for(int i=0;i<96;i++){ struct Ent*e=&ents[i];
    e->x+=e->dx; e->y+=e->dy;
    if(e->x<0||e->x>(240<<8)) e->dx=-e->dx;
    if(e->y<0||e->y>(160<<8)) e->dy=-e->dy;
    for(int j=i+1;j<96;j+=7){ struct Ent*f=&ents[j]; s32 ddx=(e->x-f->x)>>8, ddy=(e->y-f->y)>>8;
      if(ddx*ddx+ddy*ddy < 64){ e->flags^=1; f->flags^=1; } }
  }
}
static void build_oam(void){
  for(int i=0;i<96;i++){ struct Ent*e=&ents[i]; u32 x=(e->x>>8)&511, y=(e->y>>8)&255;
    shadow_oam[i*2]= y | (x<<16) | (e->flags&1? 1u<<28:0); shadow_oam[i*2+1]= e->tile; }
  for(int i=0;i<192;i++) OAM[i]=shadow_oam[i];
}
static void scroll_map(u32 f){
  for(int i=0;i<32*32;i++){ u16 t=map[i]; map[i]= (u16)((t + (i&7) + f) & 0x3FF); }
  for(int i=0;i<32*32;i++) VRAM[0x4000+i]=map[i];
}
int main(void){
  REG_DISPCNT = 0x1100;
  for(int i=0;i<96;i++){ ents[i].x=rnd()%(240<<8); ents[i].y=rnd()%(160<<8); ents[i].dx=(rnd()&511)-256; ents[i].dy=(rnd()&511)-256; ents[i].tile=i; }
  u32 acc=0, f=0;
  for(;;){
    update(); build_oam(); scroll_map(f);
    acc = mix_iwram(shadow_oam, 192, acc);
    acc += isqrt(acc & 0xFFFFF);
    f++; RESULT=acc; DONE=f;
  }
}
