/* plat.h on top of what the system gives. */
#include <stddef.h>
#include "port.h"
#include "../dex2c/plat.h"

static const struct host *host;
const uint8_t *plat_pack;
static void *back[5];
static char message[120];

uint32_t plat_ms(void) { return host->ms(); }
void plat_wait(int ms) { host->wait(ms); }
void plat_show(uint16_t *s) { host->show(s); }
int plat_sound_room(void) { return host->sound_room(); }
void plat_sound(const int16_t *p, int n) { host->sound(p, n); }
int plat_buttons(int *f) { return host->buttons(f); }
void *plat_saves(void) { return host->saves; }
void plat_log(const char *a, const char *b, int n) { }

static char *add(char *to, const char *s) { while (*s && to < message + sizeof message - 1) *to++ = *s++; *to = 0; return to; }
void plat_fatal(const char *a, const char *b, int n)
{
    char number[12], *p = number + 11; unsigned u = n < 0 ? -(unsigned)n : (unsigned)n;
    *p = 0; do *--p = '0' + u % 10; while (u /= 10);
    if (n < 0) *--p = '-';
    char *to = add(message, a); to = add(to, " "); to = add(to, b); to = add(to, " "); add(to, p);
    __builtin_longjmp(back, 1);
}
void plat_exit(void) { __builtin_longjmp(back, 1); }

_Noreturn void app_main(char *memory, uint32_t size, uint32_t for_objects);
/* Returns 0, or what went wrong. */
__attribute__((noinline, used)) const char *port_main(const struct host *h)
{
    host = h; plat_pack = h->data;
    if (h->version != PORT_VERSION) return "version";
    if (!__builtin_setjmp(back)) app_main(h->memory, h->memory_size, h->memory_size / 2);
    return message[0] ? message : 0;
}

/* First bytes of the program */
__attribute__((naked, section(".start"))) void start(void)
{
    __asm__("ldr r1, =_bss\n ldr r2, =_end\n mov r3, #0\n"
            "1: cmp r1, r2\n strlo r3, [r1], #4\n blo 1b\n"
            "ldr r1, =port_main\n bx r1\n .ltorg");
}

/* ---- What a C compiler expects ---- */

void *memcpy(void *to, const void *from, size_t n)
{
    char *t = to; const char *f = from;
    if ((((uintptr_t)t ^ (uintptr_t)f) & 3) == 0) {
        while (n && (uintptr_t)t & 3) *t++ = *f++, n--;
        size_t blocks = n / 32; n &= 31;
        if (blocks) __asm__ volatile("1: ldmia %1!, {r3-r8, r12, lr}\n pld [%1, #32]\n stmia %0!, {r3-r8, r12, lr}\n subs %2, %2, #1\n bne 1b"
                                     : "+r"(t), "+r"(f), "+r"(blocks) : : "r3", "r4", "r5", "r6", "r7", "r8", "r12", "lr", "cc", "memory");
        for (; n >= 4; n -= 4, t += 4, f += 4) *(uint32_t *)t = *(const uint32_t *)f;
    } else if ((((uintptr_t)t ^ (uintptr_t)f) & 1) == 0) {
        if (n && (uintptr_t)t & 1) *t++ = *f++, n--;
        for (; n >= 2; n -= 2, t += 2, f += 2) *(uint16_t *)t = *(const uint16_t *)f;
    }
    while (n--) *t++ = *f++;
    return to;
}
void *memmove(void *to, const void *from, size_t n)
{
    char *t = to; const char *f = from;
    if (t <= f || t >= f + n) { if (f >= t + n || t >= f + n) return memcpy(to, from, n); while (n--) *t++ = *f++; }
    else while (n--) t[n] = f[n];
    return to;
}
void *memset(void *to, int c, size_t n)
{
    char *t = to; uint32_t w = (uint8_t)c * 0x01010101u;
    while (n && (uintptr_t)t & 3) *t++ = c, n--;
    for (; n >= 16; n -= 16, t += 16) ((uint32_t *)t)[0] = ((uint32_t *)t)[1] = ((uint32_t *)t)[2] = ((uint32_t *)t)[3] = w;
    for (; n >= 4; n -= 4, t += 4) *(uint32_t *)t = w;
    while (n--) *t++ = c;
    return to;
}
int memcmp(const void *a, const void *b, size_t n)
{
    const uint8_t *x = a, *y = b;
    for (; n--; x++, y++) if (*x != *y) return *x - *y;
    return 0;
}
