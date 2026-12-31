/* What memcpy.S, memmove.S and memset.S, from Rockbox (firmware/asm/arm,
 * GPLv2 or later), need from its config.h. */
.macro ldmpc cond="", order="ia", regs
    ldm\order\cond sp!, { \regs, pc }
.endm
.macro ldrpc cond=""
    ldr\cond pc, [sp], #4
.endm
