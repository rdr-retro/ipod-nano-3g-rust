/* The part of libmad that src/mp3.rs uses, with all its memory in one block. */
#include "codeclib.h"
#include "bit.h"
#include "fixed.h"
#include "stream.h"
#include "frame.h"
#include "synth.h"
#include "layer12.h"

struct mp3 {
    struct mad_stream stream;
    struct mad_frame frame;
    struct mad_synth synth;
    mad_fixed_t samples[2][36][32];
    mad_fixed_t overlap[2][32][18];
    unsigned char main_data[MAD_BUFFER_MDLEN];
};

struct mp3_info {
    uint32_t used;      /* bytes of the input that are not needed any more */
    uint32_t frames;    /* samples per channel in the output, maybe 0 */
    uint32_t rate;
};

enum { MP3_OK, MP3_MORE, MP3_SKIPPED, MP3_BAD };

uint32_t mp3_size(void)
{
    return sizeof(struct mp3);
}

void rq_start(void);

void mp3_init(struct mp3 *m)
{
    rq_start(); /* only the first time */
    memset(m, 0, sizeof *m);
    m->frame.overlap = &m->overlap;
    /* The second one is for decoding with two processors */
    m->frame.sbsample = m->frame.sbsample_prev = &m->samples;
    m->stream.main_data = &m->main_data;
    mad_stream_init(&m->stream);
    mad_frame_init(&m->frame);
    mad_synth_init(&m->synth);
}

static int16_t clip(mad_fixed_t s)
{
    s = (s + (1 << (MAD_F_FRACBITS - 16))) >> (MAD_F_FRACBITS - 15);
    return s > 32767 ? 32767 : s < -32768 ? -32768 : s;
}

/* Decodes one frame to 16 bits stereo. The input needs 8 more bytes after
 * its end that can be read. out: 1152 pairs. */
int mp3_decode(struct mp3 *m, const unsigned char *in, uint32_t size,
               int16_t *out, struct mp3_info *info)
{
    int error;
    unsigned int i;

    info->used = info->frames = 0;
    mad_stream_buffer(&m->stream, in, size);
    m->stream.error = 0;
    error = mad_frame_decode(&m->frame, &m->stream);
    info->used = (m->stream.next_frame ? m->stream.next_frame : in) - in;
    if (error) {
        if (m->stream.error == MAD_ERROR_BUFLEN)
            return MP3_MORE;
        return MAD_RECOVERABLE(m->stream.error) ? MP3_SKIPPED : MP3_BAD;
    }

    mad_synth_frame(&m->synth, &m->frame);
    info->rate = m->frame.header.samplerate;
    info->frames = m->synth.pcm.length;
    for (i = 0; i < m->synth.pcm.length; i++) {
        *out++ = clip(m->synth.pcm.samples[0][i]);
        *out++ = clip(m->synth.pcm.samples[m->synth.pcm.channels == 2][i]);
    }
    return MP3_OK;
}

/* Only layer III */
int mad_layer_I(struct mad_stream *stream, struct mad_frame *frame)
{
    (void)frame;
    stream->error = MAD_ERROR_BADLAYER;
    return -1;
}

int mad_layer_II(struct mad_stream *stream, struct mad_frame *frame)
{
    return mad_layer_I(stream, frame);
}
