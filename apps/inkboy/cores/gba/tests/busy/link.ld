ENTRY(_start)
SECTIONS {
  . = 0x08000000;
  .text : { *(.text.start) *(.text*) *(.rodata*) }
  . = ALIGN(4);
  __iwram_lma = .;
  .iwram 0x03000000 : AT(__iwram_lma) { __iwram_start = .; *(.iwram*) *(.data*) . = ALIGN(4); __iwram_end = .; }
  .bss 0x02000000 (NOLOAD) : { *(.bss*) *(COMMON) }
  /DISCARD/ : { *(.ARM.*) *(.comment) }
}
