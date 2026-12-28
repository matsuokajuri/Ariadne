/*
 * 把 AVS2（davs2）、AVS3（uavs3d）和 EVC（xevd）的解码器接进 ffmpeg，名字用 ffmpeg 自己留的那三个。
 *
 * ffmpeg 自带的接法只按显示次序给画面。这里和别的解码器一样，设了 AV_CODEC_FLAG_LOW_DELAY
 * 就按编码次序给：送进去的第几包，出来的就是第几包的画面；没设才由这里排成显示次序。
 *
 * AVS2 和 AVS3 的解码器只会几帧一起解，不会几个线程解同一帧。所以可以先送后取：选项 held 是
 * 送进去以后先不要画面的包数，超出的才等它解完、交出来。
 */
#include <stdint.h>
#include <string.h>

#include "libavcodec/avcodec.h"
#include "libavcodec/avs3.h"
#include "libavcodec/codec_internal.h"
#include "libavcodec/decode.h"
#include "libavcodec/internal.h"
#include "libavutil/imgutils.h"
#include "libavutil/intreadwrite.h"
#include "libavutil/mem.h"
#include "libavutil/opt.h"

#include "davs2.h"
#include "uavs3d.h"
#include "xevd.h"

/* 同时解几帧；至少两帧，它们的接口就是这样写的。 */
#define THREADS_MOST 8
/* 送了还没取的，最多几包；不能超过线程数（uavs3d 只多留两个位置，davs2 多留一个）。 */
#define HELD_MOST THREADS_MOST
/* 等着轮到自己的画面最多几帧。 */
#define WAIT_MOST 64

enum { NOTHING, GOING, DONE };

/* 送进去的一包。 */
typedef struct Slot {
    int state;
    int64_t number;
    /* DONE 时：画面和它在显示次序里的位置。 */
    AVFrame *frame;
    int64_t place;
    int restart;
} Slot;

typedef struct Own {
    const AVClass *class;
    int held;

    void *dec;
    int threads;
    AVPacket *packet;
    int64_t number;
    int ended;
    Slot slots[HELD_MOST + 2];
    int first, count;

    /* 由这里排次序的：等着的画面，和最多要等几帧。 */
    struct { AVFrame *frame; int64_t place; } wait[WAIT_MOST];
    int waiting, depth;
    int64_t base, highest, shown;

    /* EVC：一个单元前面的长度占几个字节，刚解完的那一帧。 */
    int prefix;
    XEVD_IMGB *image;
    XEVD_CODED coded;
} Own;

/* 送一包：1 是有画面要来，0 是没有，负数是接着解不下去了。 */
static int start(AVCodecContext *c, uint8_t *data, int size, int64_t number);
/* 取最早送的那一包的画面。 */
static int take(AVCodecContext *c, int64_t number, AVFrame *f, int64_t *place, int *restart);
static int open_one(AVCodecContext *c);
static void close_one(AVCodecContext *c);
static void forget(AVCodecContext *c);

/* ---------- 三种共用的 ---------- */

/* 要一帧空的画面。 */
static int room(AVCodecContext *c, AVFrame *f, int width, int height, enum AVPixelFormat format)
{
    int r;
    c->pix_fmt = format;
    if (c->width != width || c->height != height) {
        r = ff_set_dimensions(c, width, height);
        if (r < 0)
            return r;
    }
    return ff_get_buffer(c, f, 0);
}

/* 还在解的都等它解完，画面存下来。换大小、跳转以前要这样。 */
static void settle(AVCodecContext *c, int keep)
{
    Own *s = c->priv_data;
    for (int i = 0; i < s->count; i++) {
        Slot *t = &s->slots[(s->first + i) % FF_ARRAY_ELEMS(s->slots)];
        if (t->state != GOING)
            continue;
        t->state = take(c, t->number, t->frame, &t->place, &t->restart) < 0 ? NOTHING : DONE;
        if (!keep || t->state == NOTHING) {
            av_frame_unref(t->frame);
            t->state = NOTHING;
        }
    }
}

/* 等着的画面里位置最前的一帧。 */
static int next_shown(Own *s, AVFrame *f)
{
    int best = 0;
    if (!s->waiting)
        return 0;
    for (int i = 1; i < s->waiting; i++)
        if (s->wait[i].place < s->wait[best].place)
            best = i;
    av_frame_move_ref(f, s->wait[best].frame);
    s->shown = s->wait[best].place;
    s->waiting--;
    FFSWAP(AVFrame *, s->wait[best].frame, s->wait[s->waiting].frame);
    s->wait[best].place = s->wait[s->waiting].place;
    return 1;
}

static int receive(AVCodecContext *c, AVFrame *f)
{
    Own *s = c->priv_data;
    const int ordered = !(c->flags & AV_CODEC_FLAG_LOW_DELAY);
    for (;;) {
        if (s->waiting > s->depth || s->waiting == WAIT_MOST ||
            (s->ended && !s->count && s->waiting))
            return next_shown(s, f) ? 0 : AVERROR_BUG;
        if (s->count > (s->ended ? 0 : FFMIN(s->held, s->threads))) {
            Slot *t = &s->slots[s->first];
            const int state = t->state;
            int r = state == DONE ? 0 : AVERROR_INVALIDDATA;
            if (state == GOING)
                r = take(c, t->number, t->frame, &t->place, &t->restart);
            s->first = (s->first + 1) % FF_ARRAY_ELEMS(s->slots);
            s->count--;
            t->state = NOTHING;
            if (r < 0) {
                av_frame_unref(t->frame);
                continue;
            }
            if (!ordered) {
                av_frame_move_ref(f, t->frame);
                return 0;
            }
            /* 位置从头数起的，都排在前面那些后面。 */
            if (t->restart || s->base + t->place < s->shown)
                s->base = s->highest + 1;
            t->place += s->base;
            s->highest = FFMAX(s->highest, t->place);
            av_frame_move_ref(s->wait[s->waiting].frame, t->frame);
            s->wait[s->waiting++].place = t->place;
            continue;
        }
        if (s->ended)
            return AVERROR_EOF;
        {
            Slot *t = &s->slots[(s->first + s->count) % FF_ARRAY_ELEMS(s->slots)];
            int r = ff_decode_get_packet(c, s->packet);
            if (r == AVERROR_EOF) {
                s->ended = 1;
                continue;
            }
            if (r < 0)
                return r;
            /* AVS3 的解码器在原处改数据；末尾留的空白也要在。 */
            r = av_packet_make_writable(s->packet);
            if (r >= 0)
                r = start(c, s->packet->data, s->packet->size, s->number);
            av_packet_unref(s->packet);
            t->state = r > 0 ? GOING : NOTHING;
            t->number = s->number++;
            s->count++;
            if (r < 0 && r != AVERROR_INVALIDDATA)
                return r;
        }
    }
}

static av_cold int begin(AVCodecContext *c)
{
    Own *s = c->priv_data;
    s->threads = av_clip(c->thread_count, 2, THREADS_MOST);
    s->prefix = 4;
    s->shown = INT64_MIN;
    s->packet = av_packet_alloc();
    if (!s->packet)
        return AVERROR(ENOMEM);
    for (int i = 0; i < FF_ARRAY_ELEMS(s->slots); i++)
        if (!(s->slots[i].frame = av_frame_alloc()))
            return AVERROR(ENOMEM);
    for (int i = 0; i < WAIT_MOST; i++)
        if (!(s->wait[i].frame = av_frame_alloc()))
            return AVERROR(ENOMEM);
    return open_one(c);
}

static av_cold int finish(AVCodecContext *c)
{
    Own *s = c->priv_data;
    if (s->dec) {
        settle(c, 0);
        close_one(c);
    }
    av_packet_free(&s->packet);
    for (int i = 0; i < FF_ARRAY_ELEMS(s->slots); i++)
        av_frame_free(&s->slots[i].frame);
    for (int i = 0; i < WAIT_MOST; i++)
        av_frame_free(&s->wait[i].frame);
    return 0;
}

static void flush(AVCodecContext *c)
{
    Own *s = c->priv_data;
    settle(c, 0);
    s->first = s->count = s->ended = 0;
    for (int i = 0; i < s->waiting; i++)
        av_frame_unref(s->wait[i].frame);
    s->waiting = 0;
    s->base = s->highest = 0;
    s->shown = INT64_MIN;
    forget(c);
}

/* 从 at 起下一个 00 00 01 的位置；没有就是 size。 */
static int next_code(const uint8_t *data, int at, int size)
{
    for (; at + 4 <= size; at++)
        if (AV_RB24(data + at) == 1)
            return at;
    return size;
}

/* 序列头后面的扩展里写着颜色，AVS2 和 AVS3 的写法一样，编号的意思也一样。 */
static void colours(AVCodecContext *c, const uint8_t *data, int size)
{
    for (int at = next_code(data, 0, size); at < size; at = next_code(data, at + 4, size)) {
        const uint8_t *b = data + at;
        if (AVS3_ISPIC(b[3]))
            return;
        /* 扩展的编号 2：视频格式三位，范围一位，有没有写颜色一位。 */
        if (b[3] != AVS3_EXTENSION_START_CODE || at + 9 > size || b[4] >> 4 != 2)
            continue;
        c->color_range = b[4] & 1 ? AVCOL_RANGE_JPEG : AVCOL_RANGE_MPEG;
        if (b[5] & 0x80) {
            const uint32_t v = AV_RB32(b + 5) << 1;
            const int primaries = v >> 24, transfer = v >> 16 & 255, matrix = v >> 8 & 255;
            if (primaries < FF_ARRAY_ELEMS(ff_avs3_color_primaries_tab))
                c->color_primaries = ff_avs3_color_primaries_tab[primaries];
            if (transfer < FF_ARRAY_ELEMS(ff_avs3_color_transfer_tab))
                c->color_trc = ff_avs3_color_transfer_tab[transfer];
            if (matrix < FF_ARRAY_ELEMS(ff_avs3_color_matrix_tab))
                c->colorspace = ff_avs3_color_matrix_tab[matrix];
        }
    }
}

/* 容器里另外存着的序列头。 */
static int stored_header(AVCodecContext *c, const uint8_t **data)
{
    const int size = c->extradata_size;
    for (int at = next_code(c->extradata, 0, size); at < size;
         at = next_code(c->extradata, at + 4, size))
        if (c->extradata[at + 3] == AVS3_SEQ_START_CODE) {
            *data = c->extradata + at;
            return size - at;
        }
    return 0;
}

/* ---------- AVS2 ---------- */

static int avs2_open(AVCodecContext *c)
{
    Own *s = c->priv_data;
    davs2_param_t p = { .threads = s->threads, .info_level = DAVS2_LOG_MAX };
    const uint8_t *data;
    const int size = stored_header(c, &data);
    s->dec = davs2_decoder_open(&p);
    if (!s->dec)
        return AVERROR(ENOMEM);
    if (size) {
        const davs2_packet_t head = { .data = data, .len = size };
        colours(c, data, size);
        davs2_decoder_start(s->dec, &head);
    }
    return 0;
}

static int avs2_start(AVCodecContext *c, uint8_t *data, int size, int64_t number)
{
    Own *s = c->priv_data;
    const davs2_packet_t packet = { .data = data, .len = size, .pts = number, .dts = number };
    colours(c, data, size);
    return davs2_decoder_start(s->dec, &packet) == DAVS2_GOT_FRAME;
}

static int avs2_take(AVCodecContext *c, int64_t number, AVFrame *f, int64_t *place, int *restart)
{
    Own *s = c->priv_data;
    davs2_seq_info_t head;
    davs2_picture_t p;
    int r;
    if (davs2_decoder_take(s->dec, number, &head, &p) != DAVS2_GOT_FRAME)
        return AVERROR_INVALIDDATA;
    const int wide = p.bytes_per_sample == 2, half = p.lines[1] == p.lines[0];
    const enum AVPixelFormat format = p.num_planes < 3 ? (wide ? AV_PIX_FMT_GRAY10 : AV_PIX_FMT_GRAY8)
        : half ? (wide ? AV_PIX_FMT_YUV422P10 : AV_PIX_FMT_YUV422P)
               : (wide ? AV_PIX_FMT_YUV420P10 : AV_PIX_FMT_YUV420P);
    r = room(c, f, p.widths[0], p.lines[0], format);
    if (r >= 0)
        for (int i = 0; i < p.num_planes; i++)
            av_image_copy_plane(f->data[i], f->linesize[i], p.planes[i], p.strides[i],
                                p.widths[i] * p.bytes_per_sample, p.lines[i]);
    *place = p.pic_order_count;
    *restart = 0;
    s->depth = av_clip(p.reorder_delay, 0, WAIT_MOST - 1);
    davs2_decoder_frame_unref(s->dec, &p);
    return r;
}

/* ---------- AVS3 ---------- */

/* 一段连着的单元：序列头和图像头连着后面的扩展，一帧的条带都在一起。 */
static int avs3_unit(const uint8_t *data, int at, int size)
{
    for (at = next_code(data, at + 4, size); at < size; at = next_code(data, at + 4, size)) {
        const int code = data[at + 3];
        if (AVS3_ISUNIT(code) || code == AVS3_SEQ_END_CODE || code == AVS3_FIRST_SLICE_START_CODE)
            return at;
    }
    return size;
}

static int avs3_open(AVCodecContext *c)
{
    Own *s = c->priv_data;
    uavs3d_cfg_t p = { .frm_threads = s->threads, .coded_order = 1 };
    const uint8_t *data;
    const int size = stored_header(c, &data);
    int err = 0;
    s->dec = uavs3d_create(&p, NULL, &err);
    if (!s->dec)
        return AVERROR(ENOMEM);
    if (size) {
        uint8_t *own = av_mallocz(size + AV_INPUT_BUFFER_PADDING_SIZE);
        if (!own)
            return AVERROR(ENOMEM);
        memcpy(own, data, size);
        colours(c, own, size);
        uavs3d_io_frm_t io = { .bs = own, .bs_len = avs3_unit(own, 0, size) };
        uavs3d_decode(s->dec, &io);
        av_free(own);
    }
    return 0;
}

static int avs3_start(AVCodecContext *c, uint8_t *data, int size, int64_t number)
{
    Own *s = c->priv_data;
    int coming = 0;
    colours(c, data, size);
    for (int at = next_code(data, 0, size); at < size;) {
        const int end = avs3_unit(data, at, size);
        uavs3d_io_frm_t io = { .bs = data + at, .bs_len = end - at, .pts = number, .dts = number };
        /* 一包只有一帧；再有的丢掉，不然后面的都对不上号。 */
        const int slice = data[at + 3] <= 0x8E;
        if (!(slice && coming)) {
            /* 换了大小：它自己换不了，要重新开一个。送之前先抄下来，它会改。 */
            uint8_t *copy = data[at + 3] == AVS3_SEQ_START_CODE ? av_memdup(data + at, end - at) : NULL;
            int r = uavs3d_decode(s->dec, &io);
            if (r == ERR_SEQ_MAININFO_CHANGED && copy) {
                settle(c, 1);
                uavs3d_delete(s->dec);
                s->dec = NULL;
                memcpy(data + at, copy, end - at);
                uavs3d_cfg_t p = { .frm_threads = s->threads, .coded_order = 1 };
                int err = 0;
                s->dec = uavs3d_create(&p, NULL, &err);
                if (!s->dec) {
                    av_free(copy);
                    return AVERROR(ENOMEM);
                }
                r = uavs3d_decode(s->dec, &io);
            }
            av_free(copy);
            if (slice && r == RET_OK)
                coming = 1;
        }
        at = end;
    }
    return coming;
}

static int avs3_take(AVCodecContext *c, int64_t number, AVFrame *f, int64_t *place, int *restart)
{
    Own *s = c->priv_data;
    uavs3d_io_frm_t io = { 0 }, to = { 0 };
    const com_seqh_t *head;
    int width, height, r;
    if (uavs3d_take(s->dec, &io) != RET_OK || !io.got_pic)
        return AVERROR_INVALIDDATA;
    head = io.seqhdr;
    /* 解出来的宽高补成了 8 的倍数。 */
    width = FFMIN(head->horizontal_size, io.width[0]);
    height = FFMIN(head->vertical_size, io.height[0]);
    r = room(c, f, width, height, io.bit_depth == 10 ? AV_PIX_FMT_YUV420P10 : AV_PIX_FMT_YUV420P);
    if (r < 0)
        return r;
    for (int i = 0; i < 3; i++) {
        to.width[i] = AV_CEIL_RSHIFT(width, i > 0);
        to.height[i] = AV_CEIL_RSHIFT(height, i > 0);
        to.stride[i] = f->linesize[i];
        to.buffer[i] = f->data[i];
    }
    io.width[0] = width;
    io.height[0] = height;
    uavs3d_img_cpy_cvt(&to, &io, io.bit_depth);
    *place = io.ptr;
    *restart = 0;
    s->depth = av_clip(head->output_reorder_delay, 0, WAIT_MOST - 1);
    return 0;
}

/* ---------- EVC ---------- */

/* 一个单元（去掉长度的）。1：解完了一帧。 */
static int evc_unit(Own *s, uint8_t *data, int size)
{
    XEVD_BITB in = { .addr = data, .bsize = size, .ssize = size };
    XEVD_STAT stat = { 0 };
    int r = xevd_decode(s->dec, &in, &stat);
    if (r < 0 || stat.nalu_type >= XEVD_NUT_SPS || stat.fnum < 0)
        return 0;
    if (s->image)
        s->image->release(s->image);
    s->image = NULL;
    return xevd_pull_coded(s->dec, &s->image, &s->coded) == XEVD_OK && s->image;
}

/* evcC：前面 18 个字节是大小、位深这些，后面是序列和图像的参数。 */
static void evc_header(AVCodecContext *c)
{
    Own *s = c->priv_data;
    uint8_t *b = c->extradata;
    int at = 18, kinds;
    if (c->extradata_size < 19 || b[0] != 1)
        return;
    s->prefix = (b[16] & 3) + 1;
    kinds = b[17];
    for (at = 18; kinds > 0 && at + 3 <= c->extradata_size; kinds--) {
        int many = AV_RB16(b + at + 1);
        at += 3;
        for (; many > 0 && at + 2 <= c->extradata_size; many--) {
            const int size = AV_RB16(b + at);
            at += 2;
            if (size > c->extradata_size - at)
                return;
            if (size >= 2)
                evc_unit(s, b + at, size);
            at += size;
        }
    }
}

static int evc_open(AVCodecContext *c)
{
    Own *s = c->priv_data;
    XEVD_CDSC p = { .threads = s->threads };
    int err = 0;
    s->dec = xevd_create(&p, &err);
    if (!s->dec)
        return AVERROR(ENOMEM);
    evc_header(c);
    return 0;
}

static int evc_start(AVCodecContext *c, uint8_t *data, int size, int64_t number)
{
    Own *s = c->priv_data;
    int coming = 0;
    while (size > s->prefix) {
        uint32_t n = 0;
        for (int i = 0; i < s->prefix; i++)
            n = n << 8 | data[i];
        data += s->prefix;
        size -= s->prefix;
        if (!n || n > size)
            break;
        if (n >= 2 && !coming)
            coming = evc_unit(s, data, n);
        data += n;
        size -= n;
    }
    /* 一包就是一帧：没解完的不会再有下文。 */
    if (!coming)
        xevd_give_up(s->dec);
    return coming;
}

static int evc_take(AVCodecContext *c, int64_t number, AVFrame *f, int64_t *place, int *restart)
{
    static const enum AVPixelFormat formats[4][3] = {
        { AV_PIX_FMT_GRAY8, AV_PIX_FMT_GRAY10, AV_PIX_FMT_GRAY12 },
        { AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUV420P10, AV_PIX_FMT_YUV420P12 },
        { AV_PIX_FMT_YUV422P, AV_PIX_FMT_YUV422P10, AV_PIX_FMT_YUV422P12 },
        { AV_PIX_FMT_YUV444P, AV_PIX_FMT_YUV444P10, AV_PIX_FMT_YUV444P12 },
    };
    Own *s = c->priv_data;
    XEVD_IMGB *p = s->image;
    int kind, depth, r;
    if (!p)
        return AVERROR_INVALIDDATA;
    s->image = NULL;
    kind = XEVD_CS_GET_FORMAT(p->cs) - XEVD_CF_YCBCR400;
    depth = XEVD_CS_GET_BIT_DEPTH(p->cs);
    /* 每个采样都占两个字节。 */
    if (kind < 0 || kind > 3 || (depth != 8 && depth != 10 && depth != 12)) {
        p->release(p);
        return AVERROR_PATCHWELCOME;
    }
    const int across = kind == 1 || kind == 2, down = kind == 1;
    const int left = p->crop_idx ? p->crop_l << across : 0, top = p->crop_idx ? p->crop_t << down : 0;
    const int width = p->w[0] - left - (p->crop_idx ? p->crop_r << across : 0);
    const int height = p->h[0] - top - (p->crop_idx ? p->crop_b << down : 0);
    if (width <= 0 || height <= 0 || left < 0 || top < 0 || width > p->w[0] || height > p->h[0]) {
        p->release(p);
        return AVERROR_INVALIDDATA;
    }
    if (s->coded.full)
        c->color_range = AVCOL_RANGE_JPEG;
    if (s->coded.described) {
        c->color_primaries = s->coded.primaries;
        c->color_trc = s->coded.transfer;
        c->colorspace = s->coded.matrix;
    }
    r = room(c, f, width, height, formats[kind][(depth - 8) / 2]);
    for (int i = 0; r >= 0 && i < (kind ? 3 : 1); i++) {
        const int x = i ? across : 0, y = i ? down : 0;
        const int w = AV_CEIL_RSHIFT(width, x), h = AV_CEIL_RSHIFT(height, y);
        const uint8_t *from = (uint8_t *)p->a[i] + (top >> y) * (ptrdiff_t)p->s[i] + (left >> x) * 2;
        for (int k = 0; k < h; k++) {
            uint8_t *to = f->data[i] + k * (ptrdiff_t)f->linesize[i];
            if (depth > 8) {
                memcpy(to, from, w * 2);
            } else {
                for (int n = 0; n < w; n++)
                    to[n] = from[n * 2];
            }
            from += p->s[i];
        }
    }
    *place = s->coded.poc;
    *restart = s->coded.idr;
    s->depth = av_clip(s->coded.delay, 0, 24);
    p->release(p);
    return r;
}

/* ---------- 各归各的 ---------- */

static int start(AVCodecContext *c, uint8_t *data, int size, int64_t number)
{
    switch (c->codec_id) {
    case AV_CODEC_ID_AVS2: return avs2_start(c, data, size, number);
    case AV_CODEC_ID_AVS3: return avs3_start(c, data, size, number);
    default:               return evc_start(c, data, size, number);
    }
}

static int take(AVCodecContext *c, int64_t number, AVFrame *f, int64_t *place, int *restart)
{
    switch (c->codec_id) {
    case AV_CODEC_ID_AVS2: return avs2_take(c, number, f, place, restart);
    case AV_CODEC_ID_AVS3: return avs3_take(c, number, f, place, restart);
    default:               return evc_take(c, number, f, place, restart);
    }
}

static int open_one(AVCodecContext *c)
{
    switch (c->codec_id) {
    case AV_CODEC_ID_AVS2: return avs2_open(c);
    case AV_CODEC_ID_AVS3: return avs3_open(c);
    default:               return evc_open(c);
    }
}

static void close_one(AVCodecContext *c)
{
    Own *s = c->priv_data;
    switch (c->codec_id) {
    case AV_CODEC_ID_AVS2:
        davs2_decoder_close(s->dec);
        break;
    case AV_CODEC_ID_AVS3:
        uavs3d_delete(s->dec);
        break;
    default:
        if (s->image)
            s->image->release(s->image);
        s->image = NULL;
        xevd_delete(s->dec);
    }
    s->dec = NULL;
}

static void forget(AVCodecContext *c)
{
    Own *s = c->priv_data;
    switch (c->codec_id) {
    case AV_CODEC_ID_AVS2:
        davs2_decoder_restart(s->dec);
        break;
    case AV_CODEC_ID_AVS3:
        uavs3d_reset(s->dec);
        break;
    default:
        /* 没有清空用的函数，重新开一个。 */
        close_one(c);
        open_one(c);
    }
}

static const AVOption options[] = {
    { "held", "packets to take in before a picture is waited for", offsetof(Own, held),
      AV_OPT_TYPE_INT, { .i64 = 0 }, 0, HELD_MOST, AV_OPT_FLAG_VIDEO_PARAM | AV_OPT_FLAG_DECODING_PARAM },
    { NULL }
};

static const AVClass class = {
    .class_name = "ariadne decoders",
    .item_name  = av_default_item_name,
    .option     = options,
    .version    = LIBAVUTIL_VERSION_INT,
};

#define DECODER(name_, long_, id_, more)                                                        \
const FFCodec ff_##name_##_decoder = {                                                          \
    .p.name         = #name_,                                                                   \
    CODEC_LONG_NAME(long_),                                                                     \
    .p.type         = AVMEDIA_TYPE_VIDEO,                                                       \
    .p.id           = id_,                                                                      \
    .p.priv_class   = more,                                                                     \
    .priv_data_size = sizeof(Own),                                                              \
    .init           = begin,                                                                    \
    .close          = finish,                                                                   \
    .flush          = flush,                                                                    \
    FF_CODEC_RECEIVE_FRAME_CB(receive),                                                         \
    .p.capabilities = AV_CODEC_CAP_DR1 | AV_CODEC_CAP_DELAY | AV_CODEC_CAP_OTHER_THREADS,       \
    .caps_internal  = FF_CODEC_CAP_NOT_INIT_THREADSAFE | FF_CODEC_CAP_SETS_FRAME_PROPS |        \
                      FF_CODEC_CAP_INIT_CLEANUP | FF_CODEC_CAP_AUTO_THREADS,                    \
}

DECODER(libdavs2, "davs2 AVS2-P2/IEEE1857.4", AV_CODEC_ID_AVS2, &class);
DECODER(libuavs3d, "uavs3d AVS3-P2/IEEE1857.10", AV_CODEC_ID_AVS3, &class);
/* 几个线程解同一帧，用不着先送后取。 */
DECODER(libxevd, "xevd EVC / MPEG-5", AV_CODEC_ID_EVC, NULL);
