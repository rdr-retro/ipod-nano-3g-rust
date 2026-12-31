/* Unpacks the system when the iPod starts: raw "deflate" data (RFC 1951),
 * made by tools/squeeze.py. It is linked with boot.s, in the internal memory,
 * and cannot use anything from the rest. The data has been checked before by
 * whoever loaded it, so here there are no checks. */
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;

#define HERE __attribute__((section(".boot.code")))
#define DATA __attribute__((section(".boot.data")))

struct bits { const u8 *in; u32 hold, count; };
struct codes { u16 count[16], symbol[288]; };

HERE static u32 bits(struct bits *b, u32 need)
{
    while (b->count < need) {
        b->hold |= (u32)*b->in++ << b->count;
        b->count += 8;
    }
    u32 value = b->hold & ((1u << need) - 1);
    b->hold >>= need;
    b->count -= need;
    return value;
}

HERE static u32 symbol(struct bits *b, const struct codes *c)
{
    int code = 0, first = 0, index = 0;
    for (int length = 1;; length++) {
        code |= bits(b, 1);
        int count = c->count[length];
        if (code - count < first)
            return c->symbol[index + code - first];
        index += count;
        first = (first + count) << 1;
        code <<= 1;
    }
}

HERE static void build(struct codes *c, const u8 *lengths, u32 n)
{
    u16 next[16];
    for (u32 i = 0; i < 16; i++)
        c->count[i] = 0;
    for (u32 i = 0; i < n; i++)
        c->count[lengths[i]]++;
    c->count[0] = 0;
    next[0] = next[1] = 0;
    for (u32 i = 1; i < 15; i++)
        next[i + 1] = next[i] + c->count[i];
    for (u32 i = 0; i < n; i++)
        if (lengths[i])
            c->symbol[next[lengths[i]]++] = i;
}

DATA static const u8 order[19] = { 16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15 };

HERE u8 *inflate(const u8 *in, u8 *out)
{
    struct bits b = { in, 0, 0 };
    struct codes literal, distance;
    u8 lengths[320];
    u32 last;

    do {
        last = bits(&b, 1);
        u32 kind = bits(&b, 2);
        if (kind == 0) {
            b.hold = b.count = 0;
            u32 n = bits(&b, 16);
            bits(&b, 16);
            while (n--)
                *out++ = bits(&b, 8);
            continue;
        }
        u32 nlit = 288, ndist = 30;
        if (kind == 1) {
            for (u32 i = 0; i < 288; i++)
                lengths[i] = i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8;
            for (u32 i = 288; i < 318; i++)
                lengths[i] = 5;
        } else {
            nlit = bits(&b, 5) + 257;
            ndist = bits(&b, 5) + 1;
            u32 n = bits(&b, 4) + 4;
            for (u32 i = 0; i < 19; i++)
                lengths[order[i]] = i < n ? bits(&b, 3) : 0;
            build(&literal, lengths, 19);
            for (u32 i = 0; i < nlit + ndist;) {
                u32 s = symbol(&b, &literal), value = 0, times;
                if (s < 16) {
                    lengths[i++] = s;
                    continue;
                }
                if (s == 16) {
                    value = lengths[i - 1];
                    times = 3 + bits(&b, 2);
                } else if (s == 17) {
                    times = 3 + bits(&b, 3);
                } else {
                    times = 11 + bits(&b, 7);
                }
                while (times--)
                    lengths[i++] = value;
            }
        }
        build(&distance, lengths + nlit, ndist);
        build(&literal, lengths, nlit);
        for (;;) {
            u32 s = symbol(&b, &literal);
            if (s < 256) {
                *out++ = s;
                continue;
            }
            if (s == 256)
                break;
            /* The tables of the RFC, worked out: 8 or 4 codes for each
             * number of extra bits. */
            u32 length, extra;
            s -= 257;
            if (s < 8) {
                length = 3 + s;
            } else if (s == 28) {
                length = 258;
            } else {
                extra = (s >> 2) - 1;
                length = 3 + ((4 + (s & 3)) << extra) + bits(&b, extra);
            }
            s = symbol(&b, &distance);
            u32 back = 1 + s;
            if (s >= 4) {
                extra = (s >> 1) - 1;
                back = 1 + ((2 + (s & 1)) << extra) + bits(&b, extra);
            }
            for (const u8 *from = out - back; length--;)
                *out++ = *from++;
        }
    } while (!last);
    return out;
}
