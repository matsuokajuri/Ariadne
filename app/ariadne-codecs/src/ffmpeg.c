/*
 * 把 ffmpeg 的解码器包成几个简单的函数，给 src/ffmpeg.rs 用。
 * 进出的数据都拷贝一份，两边不互相留指针。
 */
#include <string.h>

#include "libavcodec/avcodec.h"
#include "libavutil/channel_layout.h"
#include "libavutil/mem.h"
#include "libavutil/pixdesc.h"

typedef struct Setup {
    const char *name;
    const uint8_t *extra;
    int32_t extra_len;
    int32_t width, height;
    int32_t channels, rate, block, bits;
    int32_t threads;
    uint32_t tag;
} Setup;

typedef struct Picture {
    int32_t width, height, depth;
    /* 色度平面横竖各缩小多少（2 的几次方）。 */
    int32_t across, down;
    int32_t rgb, full, primaries, transfer, matrix;
} Picture;

typedef struct Decoder {
    AVCodecContext *ctx;
    AVFrame *frame;
    AVPacket *packet;
} Decoder;

void ariadne_ff_close(Decoder *d)
{
    if (!d)
        return;
    avcodec_free_context(&d->ctx);
    av_frame_free(&d->frame);
    av_packet_free(&d->packet);
    av_free(d);
}

Decoder *ariadne_ff_open(const Setup *s)
{
    const AVCodec *codec = avcodec_find_decoder_by_name(s->name);
    Decoder *d = codec ? av_mallocz(sizeof(*d)) : NULL;
    AVCodecContext *c;
    if (!d)
        return NULL;
    d->ctx = c = avcodec_alloc_context3(codec);
    d->frame = av_frame_alloc();
    d->packet = av_packet_alloc();
    if (!c || !d->frame || !d->packet)
        goto fail;
    if (s->extra_len > 0) {
        c->extradata = av_mallocz(s->extra_len + AV_INPUT_BUFFER_PADDING_SIZE);
        if (!c->extradata)
            goto fail;
        memcpy(c->extradata, s->extra, s->extra_len);
        c->extradata_size = s->extra_len;
    }
    c->codec_tag = s->tag;
    c->block_align = s->block;
    c->bits_per_coded_sample = s->bits;
    if (codec->type == AVMEDIA_TYPE_VIDEO) {
        c->width = c->coded_width = s->width;
        c->height = c->coded_height = s->height;
        /* 送一帧就要这一帧，见 third_party/ffmpeg/README.md。 */
        c->flags |= AV_CODEC_FLAG_LOW_DELAY;
        c->thread_type = FF_THREAD_SLICE;
        c->thread_count = s->threads;
    } else {
        c->sample_rate = s->rate;
        av_channel_layout_default(&c->ch_layout, s->channels);
    }
    if (avcodec_open2(c, codec, NULL) < 0)
        goto fail;
    return d;
fail:
    ariadne_ff_close(d);
    return NULL;
}

/* 送一包进去。0：收下了；负数：这一包坏了。 */
int32_t ariadne_ff_send(Decoder *d, const uint8_t *data, int32_t size)
{
    int r = av_new_packet(d->packet, size);
    if (r < 0)
        return r;
    memcpy(d->packet->data, data, size);
    r = avcodec_send_packet(d->ctx, d->packet);
    av_packet_unref(d->packet);
    return r;
}

/* 取下一帧，留在里面等下面几个函数来拿。1：有；0：没有了。 */
int32_t ariadne_ff_receive(Decoder *d)
{
    return avcodec_receive_frame(d->ctx, d->frame) >= 0;
}

/* 手上这帧画面的样子。0：这种像素格式不认识。 */
int32_t ariadne_ff_picture(const Decoder *d, Picture *p)
{
    const AVFrame *f = d->frame;
    const AVPixFmtDescriptor *t = av_pix_fmt_desc_get(f->format);
    if (!t || !(t->flags & AV_PIX_FMT_FLAG_PLANAR) || t->nb_components != 3 ||
        (t->flags & (AV_PIX_FMT_FLAG_BE | AV_PIX_FMT_FLAG_FLOAT)) || t->comp[0].shift)
        return 0;
    p->width = f->width;
    p->height = f->height;
    p->depth = t->comp[0].depth;
    p->across = t->log2_chroma_w;
    p->down = t->log2_chroma_h;
    p->rgb = !!(t->flags & AV_PIX_FMT_FLAG_RGB);
    p->full = f->color_range == AVCOL_RANGE_JPEG;
    p->primaries = f->color_primaries;
    p->transfer = f->color_trc;
    p->matrix = f->colorspace;
    return 1;
}

/* 把第 n 个平面一行挨一行地拷出来，每行 row 字节。放不下就返回 0。 */
int32_t ariadne_ff_plane(const Decoder *d, int32_t n, int32_t row, int32_t rows,
                         uint8_t *out, size_t size)
{
    const AVFrame *f = d->frame;
    if (n < 0 || n > 2 || !f->data[n] || row < 0 || rows < 0 ||
        (f->linesize[n] < 0 ? -(int64_t)f->linesize[n] : f->linesize[n]) < row ||
        (uint64_t)row * rows > size)
        return 0;
    for (int32_t y = 0; y < rows; y++)
        memcpy(out + (size_t)y * row, f->data[n] + (ptrdiff_t)y * f->linesize[n], row);
    return 1;
}

int32_t ariadne_ff_channels(const Decoder *d)
{
    return d->ctx->ch_layout.nb_channels;
}

int32_t ariadne_ff_rate(const Decoder *d)
{
    return d->ctx->sample_rate;
}

/* 手上这帧声音每个声道有多少个采样。 */
int32_t ariadne_ff_samples(const Decoder *d)
{
    return d->frame->nb_samples;
}

/* 把声音换成交错的浮点数拷出来。认不得的格式返回 0。 */
int32_t ariadne_ff_sound(const Decoder *d, float *out, size_t size)
{
    const AVFrame *f = d->frame;
    const int ch = f->ch_layout.nb_channels, n = f->nb_samples;
    const int apart = av_sample_fmt_is_planar(f->format);
    const enum AVSampleFormat form = av_get_packed_sample_fmt(f->format);
    if (ch <= 0 || n < 0 || (uint64_t)ch * n > size)
        return 0;
    for (int c = 0; c < ch; c++) {
        const uint8_t *from = apart ? f->extended_data[c] : f->extended_data[0];
        const int step = apart ? 1 : ch, at = apart ? 0 : c;
        switch (form) {
        case AV_SAMPLE_FMT_FLT:
            for (int i = 0; i < n; i++)
                out[(size_t)i * ch + c] = ((const float *)from)[(size_t)i * step + at];
            break;
        case AV_SAMPLE_FMT_S16:
            for (int i = 0; i < n; i++)
                out[(size_t)i * ch + c] = ((const int16_t *)from)[(size_t)i * step + at] / 32768.0f;
            break;
        case AV_SAMPLE_FMT_S32:
            for (int i = 0; i < n; i++)
                out[(size_t)i * ch + c] = ((const int32_t *)from)[(size_t)i * step + at] / 2147483648.0f;
            break;
        default:
            return 0;
        }
    }
    return 1;
}

void ariadne_ff_flush(Decoder *d)
{
    avcodec_flush_buffers(d->ctx);
}

/* 不往控制台写东西。 */
static void silent(void *a, int b, const char *c, va_list d)
{
    (void)a, (void)b, (void)c, (void)d;
}

void ariadne_ff_quiet(void)
{
    av_log_set_callback(silent);
}
