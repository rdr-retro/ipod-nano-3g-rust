#ifndef CODECLIB_H
#define CODECLIB_H
#include "config.h"
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#define betoh32(x) __builtin_bswap32(x)
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
#endif
