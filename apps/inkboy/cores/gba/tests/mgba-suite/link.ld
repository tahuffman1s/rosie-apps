ENTRY(_start)
SECTIONS {
  . = 0x08000000;
  .text : { KEEP(*(.text.start)) *(.text*) *(.rodata*) *(.glue_7*) *(.vfp11_veneer) *(.v4_bx) }
  .init_array : { __init_array_start = .; KEEP(*(.init_array*)) __init_array_end = .; }
  . = ALIGN(4);
  __iwram_lma = .;
  .iwram 0x03000000 : AT(__iwram_lma) { __iwram_start = .; *(.iwram*) *(.data*) . = ALIGN(4); __iwram_end = .; }
  .ibss (NOLOAD) : { __ibss_start = .; *(.bss .bss.*) *(COMMON) . = ALIGN(4); __ibss_end = .; }
  __ewram_lma = __iwram_lma + (__iwram_end - __iwram_start);
  .ewram 0x02000000 : AT(__ewram_lma) { __ewram_start = .; *(.ewram*) . = ALIGN(4); __ewram_end = .; }
  .sbss (NOLOAD) : { __sbss_start = .; *(.sbss*) . = ALIGN(4); __sbss_end = .; end = .; _end = .; }
  /DISCARD/ : { *(.ARM.exidx*) *(.comment) }
}
