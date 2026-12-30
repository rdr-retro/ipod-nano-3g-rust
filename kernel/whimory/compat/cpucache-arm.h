#pragma once
#include <stddef.h>
void commit_dcache_range(const void *base, size_t size);
void commit_discard_dcache_range(const void *base, size_t size);
void discard_dcache_range(const void *base, size_t size);
