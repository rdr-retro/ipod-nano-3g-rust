#include "mixer.h"
#include "plat.h"
#include <stddef.h>
void *memset(void *, int, size_t);

/* From mad/mp3.c */
struct mp3; struct mp3_info { uint32_t used, frames, rate; };
uint32_t mp3_size(void);
void mp3_init(struct mp3 *);
int mp3_decode(struct mp3 *, const unsigned char *, uint32_t, int16_t *, struct mp3_info *);

typedef struct {
    const uint8_t *data; uint32_t size, at;
    int kind, loops, volume, serial; int8_t on, paused, over;
    int slot; /* decoder for MP3, or -1 */
} Voice;
#define EFFECTS 8
#define DECODERS 3
static Voice music, effects[EFFECTS];
static int serial;
static struct { uint32_t state[8192] __attribute__((aligned(32))); int16_t pcm[1152 * 2]; int have, next, busy; } decoder[DECODERS];

static void release(Voice *v) { if (v->slot >= 0) decoder[v->slot].busy = 0; v->slot = -1; }
static void begin(Voice *v, const uint8_t *data, uint32_t size, int kind, int loops)
{
    release(v);
    v->data = data; v->size = size; v->kind = kind; v->loops = loops; v->at = 0; v->paused = v->over = 0; v->on = 1;
    if (kind == 1) {
        for (int i = v == &music ? 0 : 1; i < DECODERS; i++) if (!decoder[i].busy) {
            v->slot = i; decoder[i].busy = 1; decoder[i].have = decoder[i].next = 0; mp3_init((struct mp3 *)decoder[i].state); break;
        }
        if (v->slot < 0) v->on = 0;
    }
}
_Noreturn void plat_fatal(const char *, const char *, int);
void sound_reset(void) { if (mp3_size() > sizeof decoder[0].state) plat_fatal("decoder too big", "", mp3_size());  memset(&music, 0, sizeof music); memset(effects, 0, sizeof effects); music.slot = -1; for (int i = 0; i < EFFECTS; i++) effects[i].slot = -1; for (int i = 0; i < DECODERS; i++) decoder[i].busy = 0; }
void music_start(const uint8_t *d, uint32_t n, int kind, int loop) { begin(&music, d, n, kind, loop ? -1 : 0); }
void music_stop(void) { music.on = music.over = 0; release(&music); }
void music_pause(int p) { music.paused = p; }
int music_paused(void) { return music.on && music.paused; }
int music_playing(void) { return music.on && !music.paused; }
int music_ended(void) { int o = music.over; music.over = 0; return o; }
void music_volume(int v) { music.volume = v; }
static Voice *effect(int id) { for (int i = 0; i < EFFECTS; i++) if (effects[i].on && effects[i].serial == id) return &effects[i]; return 0; }
int effect_start(const uint8_t *d, uint32_t n, int kind, int loops, int volume)
{
    Voice *v = 0;
    for (int i = 0; i < EFFECTS && !v; i++) if (!effects[i].on) v = &effects[i];
    for (int i = 0; i < EFFECTS && !v; i++) if (effects[i].loops >= 0) v = &effects[i];
    if (!v) return 0;
    begin(v, d, n, kind, loops); v->volume = volume;
    return v->on ? v->serial = ++serial : 0;
}
void effect_stop(int id) { Voice *v = effect(id); if (v) { v->on = 0; release(v); } }
void effect_pause(int id, int p) { Voice *v = effect(id); if (v) v->paused = p; }
void effect_volume(int id, int n) { Voice *v = effect(id); if (v) v->volume = n; }
void effects_stop(void) { for (int i = 0; i < EFFECTS; i++) { effects[i].on = 0; release(&effects[i]); } }

static int mulaw(uint8_t u)
{
    u = ~u; int t = ((u & 15) << 3) + 132 << (u >> 4 & 7);
    return u & 128 ? 132 - t : t - 132;
}
/* False if the sound is over */
static int again(Voice *v)
{
    if (!v->loops) { v->on = 0; v->over = 1; release(v); return 0; }
    if (v->loops > 0) v->loops--;
    v->at = 0;
    return 1;
}
static void add(Voice *v, int32_t *mix, int n)
{
    if (!v->on || v->paused) return;
    if (v->kind == 0) {
        for (int i = 0; i < n; i++) {
            if (v->at >= v->size && !again(v)) return;
            mix[i] += mulaw(v->data[v->at++]) * v->volume;
        }
        return;
    }
    int misses = 0;
    for (int i = 0; i < n;) {
        int k = v->slot;
        if (decoder[k].next >= decoder[k].have) {
            struct mp3_info info; uint32_t left = v->size - v->at;
            int r = mp3_decode((struct mp3 *)decoder[k].state, v->data + v->at, left < 2000 ? left : 2000, decoder[k].pcm, &info);
            v->at += info.used; decoder[k].next = 0; decoder[k].have = r == 0 ? info.frames : 0;
            if (r == 3 || (r == 1 && (!info.used || v->at >= v->size)) || ++misses > 50) { if (!again(v)) return; misses = 0; }
            continue;
        }
        int m = decoder[k].have - decoder[k].next; if (m > n - i) m = n - i;
        const int16_t *p = decoder[k].pcm + 2 * decoder[k].next;
        for (int j = 0; j < m; j++, i++, p += 2) mix[i] += *p * v->volume;
        decoder[k].next += m;
    }
}
void sound_work(void)
{
    static int32_t mix[256]; static int16_t out[512];
    for (int k = 0; k < 24 && plat_sound_room() >= 256; k++) {
        memset(mix, 0, sizeof mix);
        add(&music, mix, 256);
        for (int i = 0; i < EFFECTS; i++) add(&effects[i], mix, 256);
        for (int i = 0; i < 256; i++) { int s = mix[i] >> 8; s = s > 32767 ? 32767 : s < -32768 ? -32768 : s; out[2 * i] = out[2 * i + 1] = s; }
        plat_sound(out, 256);
    }
}
