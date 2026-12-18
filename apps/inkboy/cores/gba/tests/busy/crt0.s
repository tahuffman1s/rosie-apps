    .section .text.start,"ax"
    .arm
    .global _start
_start:
    b real
    .fill 0xBC,1,0
real:
    ldr sp, =0x03007F00
    @ copy .iwram code/data
    ldr r0, =__iwram_lma
    ldr r1, =__iwram_start
    ldr r2, =__iwram_end
1:  cmp r1, r2
    ldrlo r3, [r0], #4
    strlo r3, [r1], #4
    blo 1b
    ldr r0, =main
    bx r0
    .pool
