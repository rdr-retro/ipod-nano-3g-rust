#pragma once
#include <stdint.h>
/* One piece of music and some effects at the same time. Kind 0 = mu-law, 1 = MP3.
 * Volumes from 0 to 256. Loops: -1 = always, otherwise times more. */
void music_start(const uint8_t *, uint32_t size, int kind, int loop);
void music_stop(void);
void music_pause(int);
int music_paused(void);
int music_playing(void);
int music_ended(void); /* true once */
void music_volume(int);
int effect_start(const uint8_t *, uint32_t size, int kind, int loops, int volume);
void effect_stop(int), effect_pause(int, int), effect_volume(int, int), effects_stop(void);
/* Makes sound while there is room for it */
void sound_work(void);
void sound_reset(void);
