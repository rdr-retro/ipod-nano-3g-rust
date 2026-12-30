/* What libmad expects from Rockbox. Also included from assembly. */
#ifndef CONFIG_H
#define CONFIG_H
#ifdef __arm__
#define CPU_ARM
#define CPU_ARM_CLASSIC
#define ARM_ARCH 5
#define FPM_ARM
#else
#define FPM_64BIT
#endif
#ifdef __ASSEMBLER__
/* Return, restoring registers */
.macro ldmpc cond="", order="ia", regs
    ldm\cond\order sp!, { \regs, pc }
.endm
#endif
#define ROCKBOX_LITTLE_ENDIAN 1
#define HAVE_LIMITS_H
#define NDEBUG
#define ICODE_ATTR
#define ICONST_ATTR
#define IBSS_ATTR
#define MEM_ALIGN_ATTR __attribute__((aligned(32)))
#endif
