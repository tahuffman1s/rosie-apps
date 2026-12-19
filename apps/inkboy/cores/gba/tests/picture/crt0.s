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
    ldr r0, =0x03007FFC
    ldr r1, =irq_handler
    str r1, [r0]
    ldr r0, =main
    bx r0
    .pool

    .section .iwram,"ax"
    .arm
    .global irq_handler
irq_handler:
    mov r3, #0x04000000
    ldr r2, [r3, #0x200]
    and r2, r2, r2, lsr #16
    add r3, r3, #0x200
    strh r2, [r3, #2]
    ldr r3, =0x03007FF8
    ldrh r1, [r3]
    orr r1, r1, r2
    strh r1, [r3]
    ldr r3, =counts
    tst r2, #1
    ldrne r1, [r3]
    addne r1, r1, #1
    strne r1, [r3]
    tst r2, #8
    ldrne r1, [r3, #4]
    addne r1, r1, #1
    strne r1, [r3, #4]
    tst r2, #2
    ldrne r1, [r3, #8]
    addne r1, r1, #1
    strne r1, [r3, #8]
    bx lr
    .pool

    .text
    .thumb
    .global vblank_wait
    .thumb_func
vblank_wait:
    swi 5
    bx lr
