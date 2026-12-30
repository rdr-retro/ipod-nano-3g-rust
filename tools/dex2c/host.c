/* The app on a PC, without a window: time is simulated, the buttons come from a
 * script and the screens go to files.
 * usage: game draky.pak script out-dir [saves]
 * script: lines of "ms command": b N = buttons, f N = finger, s name = screenshot,
 *         every N = screenshot each N ms, q = quit */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "plat.h"
const uint8_t *plat_pack;
static uint8_t saves[65536];
static uint32_t now; static int calls, held, finger = -1, every, shots; static uint32_t next_shot;
static FILE *script, *wave; static char dir[200], pending[200]; static uint32_t pending_at; static const char *save_file;
static double worst, total; static int frames; static struct timespec last;
static char wanted[100];
uint32_t pictures_used(void);

static void load(void) { pending[0] = 0; char l[200]; while (fgets(l, sizeof l, script)) if (sscanf(l, "%u %199[^\n]", &pending_at, pending) == 2 && l[0] != '#') return; pending[0] = 0; }
static void quit(int c)
{
    if (save_file) { FILE *f = fopen(save_file, "wb"); fwrite(saves, 1, 65536, f); fclose(f); }
    printf("end at %u ms, %d frames, average %.2f ms, worst %.1f ms, pictures %u KB\n", now, frames, frames ? total / frames : 0, worst, pictures_used() >> 10);
    fflush(stdout); _Exit(c);
}
__attribute__((weak)) void cheat(const char *s) {}
static void run(void)
{
    while (pending[0] && pending_at <= now) {
        int n; char s[100];
        if (sscanf(pending, "b %d", &n) == 1) held = n;
        else if (sscanf(pending, "f %d", &n) == 1) finger = n;
        else if (sscanf(pending, "every %d", &n) == 1) every = n, next_shot = now;
        else if (sscanf(pending, "s %99s", s) == 1) strcpy(wanted, s);
        else if (sscanf(pending, "x %99s", s) == 1) cheat(s);
        else if (pending[0] == 'q') quit(0);
        load();
    }
}
uint32_t plat_ms(void) { if (++calls > 2000) { now++; calls = 0; run(); } return now; }
void plat_wait(int ms) { while (ms-- > 0) { now++; run(); } calls = 0; }
static void shot(uint16_t *p, const char *name)
{
    char f[400]; snprintf(f, sizeof f, "%s/%s.ppm", dir, name); FILE *o = fopen(f, "wb"); fprintf(o, "P6 320 240 255\n");
    for (int i = 0; i < 76800; i++) { int c = p[i]; fputc((c >> 11) * 255 / 31, o); fputc((c >> 5 & 63) * 255 / 63, o); fputc((c & 31) * 255 / 31, o); }
    fclose(o);
}
void plat_show(uint16_t *p)
{
    struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t);
    if (frames) { double d = (t.tv_sec - last.tv_sec) * 1e3 + (t.tv_nsec - last.tv_nsec) / 1e6; total += d; if (d > worst) worst = d; }
    last = t; frames++;
    if (wanted[0]) { shot(p, wanted); wanted[0] = 0; }
    if (every && now >= next_shot) { char n[50]; sprintf(n, "t%07u", now); shot(p, n); next_shot = now + every; }
}
/* 0.2 s of sound ahead, at the simulated time */
static uint64_t given;
int plat_sound_room(void) { int64_t r = (uint64_t)now * 22050 / 1000 + 4410 - given; return r < 0 ? 0 : r; }
void plat_sound(const int16_t *p, int n) { given += n; if (wave) fwrite(p, 4, n, wave); }
int plat_buttons(int *f) { *f = finger; return held; }
void plat_log(const char *a, const char *b, int n) { printf("%u: %s %s %d\n", now, a, b, n); }
void plat_fatal(const char *a, const char *b, int n) { printf("%u: FATAL %s %s %d\n", now, a, b, n); quit(1); }
void plat_exit(void) { printf("exit\n"); quit(0); }
void *plat_saves(void) { return saves; }
_Noreturn void app_main(char *, uint32_t, uint32_t);
int main(int n, char **a)
{
    FILE *f = fopen(a[1], "rb"); fseek(f, 0, SEEK_END); long size = ftell(f); rewind(f); uint8_t *p = aligned_alloc(64, size + 64 & ~63); fread(p, 1, size, f); fclose(f); plat_pack = p;
    script = fopen(a[2], "r"); load(); strcpy(dir, a[3]); char w[300]; sprintf(w, "%s/sound.raw", dir); wave = getenv("SOUND") ? fopen(w, "wb") : 0;
    if (n > 4) { save_file = a[4]; if ((f = fopen(save_file, "rb"))) { fread(saves, 1, 65536, f); fclose(f); } }
    app_main(aligned_alloc(64, 24 << 20), 24 << 20, 14 << 20);
}
