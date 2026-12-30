#pragma once
#include "cpu.h"
#define CLOCKGATE_NAND 8
#define CLOCKGATE_NANDECC 12
static inline void clockgate_enable(int gate, int on)
{
    REG32_PTR_T gates = (REG32_PTR_T)0x3c500048;
    if (on) *gates &= ~(1u << gate); else *gates |= 1u << gate;
}
