/* In place of the decoder: silence that lasts the same */
#include <stdint.h>
#include <string.h>
struct info { uint32_t used, frames, rate; };
void mp3_init(void *p) {}
int mp3_decode(void *m, const unsigned char *p, uint32_t n, int16_t *out, struct info *i)
{
    static const int k1[] = {0,32,40,48,56,64,80,96,112,128,160,192,224,256,320}, k2[] = {0,8,16,24,32,40,48,56,64,80,96,112,128,144,160};
    i->used = i->frames = 0; if (n < 4) return 1;
    if (p[0] != 255 || (p[1] & 0xE6) != 0xE2 || p[2] >> 4 == 15 || !(p[2] >> 4)) { i->used = 1; return 2; }
    int v1 = p[1] >> 3 & 1, r = (int[]){44100, 48000, 32000, 0}[p[2] >> 2 & 3]; if (!v1) r /= p[1] & 16 ? 2 : 4;
    int size = (v1 ? 144000 * k1[p[2] >> 4] : 72000 * k2[p[2] >> 4]) / r + (p[2] >> 1 & 1);
    if (size > n) return 1;
    i->used = size; i->frames = v1 ? 1152 : 576; i->rate = r; memset(out, 0, 4 * i->frames); return 0;
}
uint32_t mp3_size(void) { return 0; }
