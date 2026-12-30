/* What the system gives to a port, a program that is loaded apart from it:
 * the same as in kernel/src/port.rs. */
#pragma once
#include <stdint.h>
struct host {
    uint32_t version;
    uint32_t (*ms)(void);
    void (*wait)(int ms);
    void (*show)(const uint16_t *screen);          /* 320 x 240, RGB565 */
    int (*sound_room)(void);                       /* pairs that fit now */
    void (*sound)(const int16_t *pairs, int count); /* 22050 Hz, stereo */
    int (*buttons)(int *finger);                   /* as in plat.h */
    void *saves;                                   /* 64 KB */
    char *memory;
    uint32_t memory_size;
    const uint8_t *data;                           /* what came with the port */
};
#define PORT_VERSION 1
