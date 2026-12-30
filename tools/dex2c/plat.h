/* What each machine has to provide. */
#pragma once
#include <stdint.h>

uint32_t plat_ms(void);
/* Waits while it keeps the sound going */
void plat_wait(int ms);
/* The picture is complete: 320 x 240, RGB565 */
void plat_show(uint16_t *screen);
/* Pairs of samples that fit now, and more sound: 16 bits, stereo, 22050 Hz */
int plat_sound_room(void);
void plat_sound(const int16_t *pairs, int count);
/* Buttons held, and the finger on the wheel: 0 to 95 clockwise from the top, or -1 */
enum { B_CENTRE = 1, B_RIGHT = 2, B_LEFT = 4, B_PLAY = 8, B_MENU = 16 };
int plat_buttons(int *finger);
void plat_log(const char *what, const char *where, int number);
_Noreturn void plat_fatal(const char *what, const char *where, int number);
/* Ends the game */
_Noreturn void plat_exit(void);
/* 64 KB that last from one game to the next */
void *plat_saves(void);
/* The packed resources */
extern const uint8_t *plat_pack;
/* Memory for pictures */
void *big_alloc(uint32_t);
void big_free(void *);
