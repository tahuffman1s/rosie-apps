    .section .text.start,"ax"
    .arm
    .global _start
_start:
    b real
    .fill 0xBC,1,0
real:
    mov r0, #0x12
    msr cpsr_c, r0
    ldr sp, =0x03007FA0
    mov r0, #0x1F
    msr cpsr_c, r0
    ldr sp, =0x03007F00
    ldr r0, =__iwram_lma
    ldr r1, =__iwram_start
    ldr r2, =__iwram_end
1:  cmp r1, r2
    ldrlo r3, [r0], #4
    strlo r3, [r1], #4
    blo 1b
    ldr r0, =__ewram_lma
    ldr r1, =__ewram_start
    ldr r2, =__ewram_end
1:  cmp r1, r2
    ldrlo r3, [r0], #4
    strlo r3, [r1], #4
    blo 1b
    mov r3, #0
    ldr r1, =__ibss_start
    ldr r2, =__ibss_end
1:  cmp r1, r2
    strlo r3, [r1], #4
    blo 1b
    ldr r1, =__sbss_start
    ldr r2, =__sbss_end
1:  cmp r1, r2
    strlo r3, [r1], #4
    blo 1b
    ldr r0, =main
    mov lr, pc
    bx r0
2:  b 2b
    .pool
