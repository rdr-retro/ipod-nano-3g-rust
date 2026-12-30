#pragma once
#include "cpu.h"
#ifndef MIN
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#endif
#define ARRAYLEN(a) (sizeof(a) / sizeof((a)[0]))
#define TIME_BEFORE(a, b) ((long)((unsigned long)(a) - (unsigned long)(b)) < 0)
void udelay(unsigned us);
