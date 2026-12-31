/* The other names that compilers for ARM use. In memset() for them the size
 * goes before the value. The same names in Rust's library copy one word each
 * time; those are weak, and these win. */
    .syntax unified
    .text
    .arm
    .global __aeabi_memcpy, __aeabi_memcpy4, __aeabi_memcpy8
    .global __aeabi_memmove, __aeabi_memmove4, __aeabi_memmove8
    .global __aeabi_memset, __aeabi_memset4, __aeabi_memset8
    .global __aeabi_memclr, __aeabi_memclr4, __aeabi_memclr8
__aeabi_memcpy:
__aeabi_memcpy4:
__aeabi_memcpy8:
    b memcpy
__aeabi_memmove:
__aeabi_memmove4:
__aeabi_memmove8:
    b memmove
__aeabi_memclr:
__aeabi_memclr4:
__aeabi_memclr8:
    mov r2, #0
__aeabi_memset:
__aeabi_memset4:
__aeabi_memset8:
    mov r3, r1
    mov r1, r2
    mov r2, r3
    b memset
