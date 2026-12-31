@ First code to run, from 0x22000000 (internal memory): turns on the external
@ memory with the setup of Rockbox's bootloader, moves the system there and
@ jumps to it.
.section .text.start, "ax", %progbits
.global _start
.arm
_start:
    msr cpsr_c, #0xd3               @ supervisor mode, IRQ and FIQ off
    mrc p15, 0, r0, c1, c0, 0
    bic r0, r0, #0x1000             @ instruction cache off
    bic r0, r0, #0x5                @ MMU and data cache off
    mcr p15, 0, r0, c1, c0, 0
1:  mrc p15, 0, apsr_nzcv, c7, c10, 3 @ clean the data cache
    bne 1b
    mov r0, #0
    mcr p15, 0, r0, c7, c10, 4      @ drain the write buffer
    mcr p15, 0, r0, c7, c5, 0       @ invalidate the instruction cache

    @ USB leaves us in our place, but from the boot chip it can be another
    @ one. A small piece of code away from both moves everything.
    adr r4, _start
    ldr r5, =0x22000000
    cmp r4, r5
    beq 13f
    ldr r6, =0x2201f700             @ the longest that it can be
    adr r0, move
    ldr r1, =0x2203ff80
    mov r7, r1
    ldmia r0, {r8-r12}
    stmia r1, {r8-r12}
    mov r1, r5
    bx r7
move:
    ldr r2, [r4], #4
    str r2, [r1], #4
    cmp r1, r6
    blo move
    bx r5
13:

    @ Processor from 108 to 216 MHz, buses from 54 and 27 to 108 and 54: what
    @ Rockbox uses, and what the memory setup below is meant for. PLL 2 is
    @ started apart, 12 MHz * 36 / 2, and then everything changes to it.
    ldr r0, =0x3c500000
    ldr r1, =0x01002401
    str r1, [r0, #0x28]
    ldr r1, =32400                  @ time to settle
    str r1, [r0, #0x38]
    ldr r1, [r0, #0x44]
    bic r1, r1, #0x140              @ from the crystal
    orr r1, r1, #0x4                @ start
    str r1, [r0, #0x44]
    mov r2, #0x100000
6:  ldr r1, [r0, #0x40]
    tst r1, #0x4
    bne 7f
    subs r2, r2, #1
    bne 6b
    b 8f                            @ no luck: stay at 108 MHz
7:  ldr r1, [r0, #0x44]
    orr r1, r1, #0x40000            @ its output on
    str r1, [r0, #0x44]
    mov r2, #0x1000
9:  subs r2, r2, #1
    bne 9b
    ldr r1, [r0]
    mov r1, r1, lsr #16
    mov r1, r1, lsl #16
    orr r1, r1, #0x3000             @ system clock from PLL 2
    str r1, [r0]
8:
    @ memory clock on
    ldr r1, [r0]
    bic r1, r1, #0x80000000
    str r1, [r0]

    ldr r0, =setup
    ldr r1, =setup_end
    bl write_pairs
    ldr r2, =0x38100000             @ memory controller
    ldr r3, [r2, #0x314]
    bic r3, r3, #0x10
    str r3, [r2, #0x314]
    add r4, r2, #0x2c
    mov r5, #0x24
2:  ldr r3, [r4]
    bic r3, r3, #0x01000000
    str r3, [r4], #4
    subs r5, r5, #1
    bne 2b
    ldr r3, =0x540
    str r3, [r2, #0x1cc]
    ldr r3, [r2, #0x1d4]
    orr r3, r3, #0x80
    str r3, [r2, #0x1d4]
    ldr r0, =commands
    ldr r1, =commands_end
    bl write_pairs
    ldr r2, =0x38100000
    ldr r3, [r2, #0x08]
    orr r3, r3, #0x61000            @ automatic refresh
    str r3, [r2, #0x08]
    mov r5, #0x10000
3:  subs r5, r5, #1
    bne 3b

    mrc p15, 0, r0, c1, c0, 0       @ instruction cache on, for this
    orr r0, r0, #0x1000
    mcr p15, 0, r0, c1, c0, 0
    ldr sp, =0x22040000             @ behind the image
    ldr r0, =_system_load           @ unpack the system: see inflate.c
    ldr r1, =_system
    bl inflate
    ldr r1, =_system_end
    ldr r2, =_bss_end               @ and clear its variables
    mov r3, #0
5:  cmp r1, r2
    strlo r3, [r1], #4
    blo 5b

    ldr sp, =_stack_top
    ldr pc, =main

write_pairs:                        @ address, value; from r0 to r1
    ldmia r0!, {r2, r3}
    str r3, [r2]
    cmp r0, r1
    blo write_pairs
    bx lr
.ltorg

setup:
    .word 0x38100000, 0x1000100d
    .word 0x381000f0, 0
    .word 0x38100008, 0x4105d
    .word 0x38100010, 0x1fb621
    .word 0x38100200, 0x1845
    .word 0x38100204, 0x1845
    .word 0x38100210, 0x1800
    .word 0x38100214, 0x1800
    .word 0x38100220, 0x1845
    .word 0x38100224, 0x1845
    .word 0x38100230, 0x1885
    .word 0x38100234, 0x1885
    .word 0x38100014, 0x19
    .word 0x38100018, 0x19
    .word 0x3810001c, 0x790682b
setup_end:

@ Commands to the memory chip. 0x33 = nothing, 0x233 = close all banks,
@ 0x333 = refresh, 0x133 = set the mode in 0x3810000c.
.macro command value, empty
    .word 0x38100004, \value
    .rept \empty
    .word 0x38100004, 0x33
    .endr
.endm
commands:
    command 0x33, 1
    command 0x233, 3
    command 0x333, 3
    command 0x333, 3
    .word 0x3810000c, 0x33
    command 0x133, 3
    .word 0x3810000c, 0x8040
    command 0x133, 3
commands_end:
