/* Runs a port on a PC inside qemu-arm, in place of the system: the same bytes
 * at the same addresses. Time is simulated.
 * usage: qemu-arm emulate game.port script out-dir     (script as in dex2c/host.c) */
#include "port.h"
#include <stddef.h>
static long sys(long n, long a, long b, long c, long d, long e, long f)
{
    register long r7 __asm__("r7") = n, r0 __asm__("r0") = a, r1 __asm__("r1") = b, r2 __asm__("r2") = c, r3 __asm__("r3") = d, r4 __asm__("r4") = e, r5 __asm__("r5") = f;
    __asm__ volatile("svc 0" : "+r"(r0) : "r"(r7), "r"(r1), "r"(r2), "r"(r3), "r"(r4), "r"(r5) : "memory"); return r0;
}
static int len(const char *s) { int n = 0; while (s[n]) n++; return n; }
static void say(const char *s) { sys(4, 1, (long)s, len(s), 0, 0, 0); }
static void quit(int c) { sys(248, c, 0, 0, 0, 0, 0); for (;;); }
static long file(const char *n, long flags) { long r = sys(5, (long)n, flags, 0644, 0, 0, 0); if (r < 0) { say(n); say(": cannot open\n"); quit(2); } return r; }
static void number(uint32_t n, char *to, int digits) { while (digits--) to[digits] = '0' + n % 10, n /= 10; }
static uint32_t now, every, next_shot, frames; static int held, finger = -1, calls; static char script[200000], *at = script; static const char *dir; static int wanted;
static int cost;
static uint32_t value(void) { while (*at == ' ') at++; int neg = *at == '-'; at += neg; uint32_t v = 0; while (*at >= '0' && *at <= '9') v = v * 10 + *at++ - '0'; return neg ? -v : v; }
static void run(void)
{
    for (;;) {
        char *line = at; if (!*at) return;
        uint32_t t = value(); if (t > now) { at = line; return; }
        while (*at == ' ') at++;
        char c = *at++;
        if (c == 'b') held = value(); else if (c == 'f') finger = value(); else if (c == 'e') { at += 4; every = value(); next_shot = now; }
        else if (c == 'c') cost = value(); else if (c == 's') wanted = 1; else if (c == 'q') { char m[] = "end, frames 000000\n"; number(frames, m + 12, 6); say(m); quit(0); }
        while (*at && *at != '\n') at++;
        if (*at) at++;
    }
}
static uint32_t ms(void) { if (++calls > 2000) now++, calls = 0, run(); return now; }
static void wait(int n) { while (n-- > 0) now++, run(); calls = 0; }
static int cost; /* of a screen, in ms: script command c */
static void show(const uint16_t *p)
{
    frames++; for (int i = cost; i > 0; i--) now++;
    if (!wanted && !(every && now >= next_shot)) return;
    wanted = 0; next_shot = now + every;
    static uint8_t out[15 + 230400] = "P6 320 240 255\n"; char n[200], *t = n; for (const char *s = dir; *s;) *t++ = *s++;
    __builtin_memcpy(t, "/t0000000.ppm", 14); number(now, t + 2, 7);
    for (int i = 0; i < 76800; i++) { int c = p[i]; out[15 + 3 * i] = (c >> 11) << 3; out[16 + 3 * i] = (c >> 5 & 63) << 2; out[17 + 3 * i] = (c & 31) << 3; }
    long f = file(n, 1 | 64 | 512); sys(4, f, (long)out, sizeof out, 0, 0, 0); sys(6, f, 0, 0, 0, 0, 0);
}
static uint32_t given; static long wave;
static int room(void) { int r = now * 22 + now / 20 + 3500 - given; return r < 0 ? 0 : r; }
static void sound(const int16_t *p, int n) { given += n; sys(4, wave, (long)p, 4 * n, 0, 0, 0); }
static int buttons(int *f) { run(); *f = finger; return held; }
void *memcpy(void *t, const void *f, size_t n) { char *a = t; const char *b = f; while (n--) *a++ = *b++; return t; }
void *memset(void *t, int c, size_t n) { char *a = t; while (n--) *a++ = c; return t; }
__attribute__((used)) void go(long *sp)
{
    char **a = (char **)(sp + 1); dir = a[3];
    if (sys(192, 0x08000000, 32 << 20, 7, 0x32, -1, 0) != 0x08000000) { say("no memory\n"); quit(2); }
    long f = file(a[1], 0); char *p = (char *)0x08400000; for (long n; (n = sys(3, f, (long)p, 1 << 20, 0, 0, 0)) > 0;) p += n;
    f = file(a[2], 0); sys(3, f, (long)script, sizeof script - 1, 0, 0, 0);
    char n[200], *t = n; for (const char *s = dir; *s;) *t++ = *s++; __builtin_memcpy(t, "/sound.raw", 11); wave = file(n, 1 | 64 | 512);
    uint32_t *head = (uint32_t *)0x08400000; memcpy((void *)0x08C00000, head + 16, head[2]);
    memset((void *)0x08E00000, 0xA5, 14 << 20); memset((char *)0x08C00000 + head[2], 0xA5, 0x200000 - head[2]);
    struct host h = {PORT_VERSION, ms, wait, show, room, sound, buttons, (void *)0x083F0000, (char *)0x08E00000, 14 << 20, (uint8_t *)(head + 16) + head[2]};
    const char *e = ((const char *(*)(struct host *))0x08C00000)(&h);
    say(e ? "FAILED: " : "left the game"); if (e) say(e); say("\n"); quit(e ? 1 : 0);
}
__attribute__((naked)) void _start(void) { __asm__("mov r0, sp\n bic sp, sp, #7\n b go"); }
