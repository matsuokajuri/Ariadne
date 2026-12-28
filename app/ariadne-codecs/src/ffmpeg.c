/*
 * 把 ffmpeg 的拆包器和解码器包成几个简单的函数，给 src/ffmpeg.rs 用。只在单独的解码进程里运行。
 *
 * 文件整个在内存里（映射进来的），拆包器只读这一段；没有编进任何联网或打开别的文件的部分。
 * 解码器进出的数据都拷贝一份，两边不互相留指针。
 */
#include <string.h>

#include "libavcodec/avcodec.h"
#include "libavcodec/raw.h"
#include "libavformat/avformat.h"
#include "libavutil/channel_layout.h"
#include "libavutil/display.h"
#include "libavutil/intfloat.h"
#include "libavutil/mem.h"
#include "libavutil/opt.h"
#include "libavutil/pixdesc.h"

/* 一路流的参数，全是数，顺序和 src/ffmpeg.rs 里的 `N` 一致。 */
enum {
    N_KIND, N_CODEC, N_TAG, N_FORMAT, N_PROFILE, N_LEVEL, N_FIELD,
    N_WIDTH, N_HEIGHT, N_ASPECT_NUM, N_ASPECT_DEN,
    N_RANGE, N_PRIMARIES, N_TRANSFER, N_MATRIX, N_CHROMA,
    N_CHANNELS, N_MASK, N_RATE, N_BLOCK, N_BITS, N_RAW_BITS, N_FRAME,
    N_BITRATE, N_BASE_NUM, N_BASE_DEN, N_FPS_NUM, N_FPS_DEN,
    N_START, N_LENGTH, N_ROTATION, N_KNOWN, N_ID, N_INTRA, N_DELAY, N_GROUP, N_COUNT
};

/* 跟着一包来的附加数据写在它前面：八个字节的记号、长度、内容。 */
#define MARK_PALETTE "\0ARIpal\xFF"
#define MARK_SETUP "\0ARIext\xFF"
/* 没有内容，只说这一包是关键帧；有的解码器靠它决定要不要加上前一帧。 */
#define MARK_KEY "\0ARIkey\xFF"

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
    /* 手上这帧的样子；shown 是 0 时还没看过，拿不了平面。 */
    Picture picture;
    int shown;
} Decoder;

typedef struct Movie {
    AVFormatContext *f;
    AVPacket *packet;
    const uint8_t *data;
    int64_t size, at;
} Movie;

/* 拆包有没有在往前走：读了多少、拆了几包。只增不减，别的线程来看它变没变。 */
static volatile int64_t moved;

int64_t ariadne_ff_moved(void)
{
    return moved;
}

typedef struct Packet {
    int32_t stream, key, size;
    /* 前面要补多少附加数据（调色板、新的设置），见 ariadne_ff_side。 */
    int32_t side;
    int64_t pts, dts, length, pos;
    const uint8_t *data;
} Packet;

/* ---------- 解码 ---------- */

void ariadne_ff_close(Decoder *d)
{
    if (!d)
        return;
    avcodec_free_context(&d->ctx);
    av_frame_free(&d->frame);
    av_packet_free(&d->packet);
    av_free(d);
}

/* 按名字或者按 n 里的编号打开；n 是上面那一串数。 */
Decoder *ariadne_ff_open(const char *name, const int64_t *n, const uint8_t *extra,
                         int32_t extra_len, int32_t threads)
{
    const AVCodec *codec = name ? avcodec_find_decoder_by_name(name)
                                : avcodec_find_decoder((enum AVCodecID)n[N_CODEC]);
    Decoder *d = codec ? av_mallocz(sizeof(*d)) : NULL;
    AVCodecContext *c;
    if (!d)
        return NULL;
    d->ctx = c = avcodec_alloc_context3(codec);
    d->frame = av_frame_alloc();
    d->packet = av_packet_alloc();
    if (!c || !d->frame || !d->packet)
        goto fail;
    if (extra_len > 0) {
        c->extradata = av_mallocz(extra_len + AV_INPUT_BUFFER_PADDING_SIZE);
        if (!c->extradata)
            goto fail;
        memcpy(c->extradata, extra, extra_len);
        c->extradata_size = extra_len;
    }
    c->codec_tag = (uint32_t)n[N_TAG];
    c->block_align = (int)n[N_BLOCK];
    c->bits_per_coded_sample = (int)n[N_BITS];
    c->bits_per_raw_sample = (int)n[N_RAW_BITS];
    c->bit_rate = n[N_BITRATE];
    if (!name) {
        c->profile = (int)n[N_PROFILE];
        c->level = (int)n[N_LEVEL];
    }
    if (n[N_BASE_NUM] > 0 && n[N_BASE_DEN] > 0)
        c->pkt_timebase = (AVRational){ (int)n[N_BASE_NUM], (int)n[N_BASE_DEN] };
    if (codec->type == AVMEDIA_TYPE_VIDEO) {
        c->width = c->coded_width = (int)n[N_WIDTH];
        c->height = c->coded_height = (int)n[N_HEIGHT];
        if (!name) {
            c->pix_fmt = (enum AVPixelFormat)n[N_FORMAT];
            c->field_order = (enum AVFieldOrder)n[N_FIELD];
            c->color_range = (enum AVColorRange)n[N_RANGE];
            c->color_primaries = (enum AVColorPrimaries)n[N_PRIMARIES];
            c->color_trc = (enum AVColorTransferCharacteristic)n[N_TRANSFER];
            c->colorspace = (enum AVColorSpace)n[N_MATRIX];
            c->chroma_sample_location = (enum AVChromaLocation)n[N_CHROMA];
        }
        /* 送一帧就要这一帧，见 third_party/ffmpeg/README.md；不知道显示次序的，由解码器排。 */
        if (!n[N_DELAY])
            c->flags |= AV_CODEC_FLAG_LOW_DELAY;
        else
            c->has_b_frames = (int)n[N_DELAY];
        c->thread_type = FF_THREAD_SLICE;
        c->thread_count = threads;
    } else {
        c->sample_rate = (int)n[N_RATE];
        c->frame_size = (int)n[N_FRAME];
        if (!name)
            c->sample_fmt = (enum AVSampleFormat)n[N_FORMAT];
        if (n[N_MASK])
            av_channel_layout_from_mask(&c->ch_layout, (uint64_t)n[N_MASK]);
        else
            av_channel_layout_default(&c->ch_layout, (int)n[N_CHANNELS]);
    }
    if (avcodec_open2(c, codec, NULL) < 0)
        goto fail;
    return d;
fail:
    ariadne_ff_close(d);
    return NULL;
}

/*
 * AVS2 和 AVS3 的解码器几帧一起解：送进去以后先不要画面的包数（见 ariadne-ffmpeg 的 decoders.c）。
 * 0：这个解码器没有这回事，送一包就有一帧。
 */
int32_t ariadne_ff_hold(Decoder *d, int32_t packets)
{
    return d->ctx->codec->priv_class && av_opt_set_int(d->ctx->priv_data, "held", packets, 0) >= 0;
}

/* 送一包进去。0：收下了；负数：这一包坏了。 */
int32_t ariadne_ff_send(Decoder *d, const uint8_t *data, int32_t size)
{
    int r = 0;
    while (size >= 12 && !r) {
        const enum AVPacketSideDataType kind =
            !memcmp(data, MARK_PALETTE, 8) ? AV_PKT_DATA_PALETTE :
            !memcmp(data, MARK_SETUP, 8) ? AV_PKT_DATA_NEW_EXTRADATA : AV_PKT_DATA_NB;
        if (!memcmp(data, MARK_KEY, 8)) {
            d->packet->flags |= AV_PKT_FLAG_KEY;
            data += 12;
            size -= 12;
            continue;
        }
        const uint32_t len = data[8] | data[9] << 8 | data[10] << 16 | (uint32_t)data[11] << 24;
        uint8_t *to;
        if (kind == AV_PKT_DATA_NB || len > (uint32_t)size - 12)
            break;
        to = av_packet_new_side_data(d->packet, kind, len);
        if (to)
            memcpy(to, data + 12, len);
        data += 12 + len;
        size -= 12 + (int32_t)len;
    }
    if (av_grow_packet(d->packet, size) < 0) {
        av_packet_unref(d->packet);
        return AVERROR(ENOMEM);
    }
    memcpy(d->packet->data, data, size);
    r = avcodec_send_packet(d->ctx, d->packet);
    av_packet_unref(d->packet);
    return r;
}

/* 到头了：让解码器把还攒着的交出来。之后要 flush 才能接着送。 */
void ariadne_ff_end(Decoder *d)
{
    avcodec_send_packet(d->ctx, NULL);
}

/* 取下一帧，留在里面等下面几个函数来拿。1：有；0：没有了。 */
int32_t ariadne_ff_receive(Decoder *d)
{
    d->shown = 0;
    return avcodec_receive_frame(d->ctx, d->frame) >= 0;
}

/* 三个平面分开、小端、不用移位：照抄就行。 */
static int plain_enough(const AVPixFmtDescriptor *t)
{
    const int across = t->log2_chroma_w, down = t->log2_chroma_h;
    return (t->flags & AV_PIX_FMT_FLAG_PLANAR) && t->nb_components >= 3 &&
           !(t->flags & (AV_PIX_FMT_FLAG_BE | AV_PIX_FMT_FLAG_FLOAT | AV_PIX_FMT_FLAG_BITSTREAM)) &&
           !t->comp[0].shift && t->comp[0].depth <= 16 && t->comp[1].plane != t->comp[2].plane &&
           across <= 2 && down <= 1 && !(across == 2 && down);
}

/* 手上这帧画面的样子。0：这种像素格式放不了。 */
int32_t ariadne_ff_picture(Decoder *d, Picture *p)
{
    const AVFrame *f = d->frame;
    const AVPixFmtDescriptor *t = av_pix_fmt_desc_get(f->format);
    int gray, deep = 0, same = 1;
    if (!t || (t->flags & (AV_PIX_FMT_FLAG_HWACCEL | AV_PIX_FMT_FLAG_BAYER | AV_PIX_FMT_FLAG_XYZ)))
        return 0;
    /* 黑白的和带调色板的都当 RGB 给出去。 */
    gray = t->nb_components < 3;
    for (int c = 0; c < t->nb_components && c < 3; c++) {
        same &= t->comp[c].depth == t->comp[0].depth;
        if (t->comp[c].depth > deep)
            deep = t->comp[c].depth;
    }
    memset(p, 0, sizeof(*p));
    p->width = f->width;
    p->height = f->height;
    p->depth = deep <= 8 ? 8 : (t->flags & AV_PIX_FMT_FLAG_FLOAT) || !same ? 16 : deep;
    p->rgb = gray || (t->flags & (AV_PIX_FMT_FLAG_RGB | AV_PIX_FMT_FLAG_PAL));
    if (!p->rgb) {
        p->across = t->log2_chroma_w;
        p->down = t->log2_chroma_h;
        /* 色度横竖都只有四分之一的（YUV410），补成一半。 */
        if (p->down > 1 || (p->across > 1 && p->down))
            p->across = p->down = 1;
    }
    p->full = f->color_range == AVCOL_RANGE_JPEG;
    p->primaries = f->color_primaries;
    p->transfer = f->color_trc;
    p->matrix = f->colorspace;
    d->picture = *p;
    d->shown = 1 + plain_enough(t);
    return 1;
}

/* 半精度的浮点数。 */
static float half(uint32_t h)
{
    const uint32_t e = h >> 10 & 31, m = h & 1023;
    const float v = !e ? m / 16777216.0f : e == 31 ? !m : av_int2float((e + 112) << 23 | m << 13);
    return h & 0x8000 ? -v : v;
}

/* 读一行里的一个分量，换成要给出去的深浅。 */
static void line(const AVFrame *f, const AVPixFmtDescriptor *t, int c, int y, int w,
                 int depth, uint32_t *tmp, uint8_t *out)
{
    const int from = t->comp[c].depth;
    const uint32_t most = from < 32 ? (1u << from) - 1 : 0, full = depth > 8 ? 65535 : 255;
    uint16_t *wide = (uint16_t *)out;
    if (from == 8 && !t->comp[c].shift && !(t->flags & AV_PIX_FMT_FLAG_BITSTREAM)) {
        const uint8_t *s = f->data[t->comp[c].plane] + (ptrdiff_t)y * f->linesize[t->comp[c].plane] +
                           t->comp[c].offset;
        const int step = t->comp[c].step;
        for (int x = 0; x < w; x++)
            out[x] = s[(size_t)x * step];
        return;
    }
    av_read_image_line2(tmp, (const uint8_t **)f->data, f->linesize, t, 0, y, c, w, 0, 4);
    if (t->flags & AV_PIX_FMT_FLAG_FLOAT) {
        for (int x = 0; x < w; x++) {
            const float v = from == 16 ? half(tmp[x]) : av_int2float(tmp[x]);
            wide[x] = v > 0 ? v < 1 ? (uint16_t)(v * 65535 + 0.5f) : 65535 : 0;
        }
        return;
    }
    if (f->format == AV_PIX_FMT_MONOWHITE)
        for (int x = 0; x < w; x++)
            tmp[x] ^= 1;
    if (depth > 8)
        for (int x = 0; x < w; x++)
            wide[x] = (uint16_t)(from == depth ? tmp[x] : (uint64_t)tmp[x] * full / most);
    else
        for (int x = 0; x < w; x++)
            out[x] = (uint8_t)(tmp[x] * full / most);
}

/* 把第 n 个平面一行挨一行地拷出来，每行 row 字节；RGB 的三个平面是绿、蓝、红。放不下就返回 0。 */
int32_t ariadne_ff_plane(const Decoder *d, int32_t n, int32_t row, int32_t rows,
                         uint8_t *out, size_t size)
{
    static const uint8_t order[3] = { 1, 2, 0 }, palette[3] = { 1, 0, 2 };
    const AVFrame *f = d->frame;
    const AVPixFmtDescriptor *t = av_pix_fmt_desc_get(f->format);
    const Picture *p = &d->picture;
    const int wide = p->depth > 8, w = row >> wide;
    int across = 0, down = 0, c = n, have;
    uint32_t *tmp;
    if (!d->shown || n < 0 || n > 2 || row <= 0 || rows <= 0 || (uint64_t)row * rows > size ||
        w > p->width || rows > p->height)
        return 0;
    if (d->shown > 1) {
        if (!f->data[n] || (f->linesize[n] < 0 ? -(int64_t)f->linesize[n] : f->linesize[n]) < row)
            return 0;
        for (int32_t y = 0; y < rows; y++)
            memcpy(out + (size_t)y * row, f->data[n] + (ptrdiff_t)y * f->linesize[n], row);
        return 1;
    }
    if (t->flags & AV_PIX_FMT_FLAG_PAL) {
        for (int y = 0; y < rows; y++) {
            const uint8_t *s = f->data[0] + (ptrdiff_t)y * f->linesize[0];
            for (int x = 0; x < w; x++)
                out[(size_t)y * row + x] = f->data[1][s[x] * 4 + palette[n]];
        }
        return 1;
    }
    if (t->nb_components < 3)
        c = 0;
    else if (p->rgb)
        c = order[n];
    else if (n) {
        across = t->log2_chroma_w - p->across;
        down = t->log2_chroma_h - p->down;
    }
    have = AV_CEIL_RSHIFT(w, across);
    if (!(tmp = av_malloc_array(have, sizeof(*tmp))))
        return 0;
    for (int y = 0; y < rows; y++) {
        uint8_t *to = out + (size_t)y * row;
        if (y & ((1 << down) - 1)) {
            memcpy(to, to - row, row);
            continue;
        }
        line(f, t, c, y >> down, have, p->depth, tmp, to);
        for (int x = w - 1; across && x >= 0; x--) {
            if (wide)
                ((uint16_t *)to)[x] = ((uint16_t *)to)[x >> across];
            else
                to[x] = to[x >> across];
        }
    }
    av_free(tmp);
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

/* 手上这帧声音：几个声道、每秒多少、每个声道有多少个采样。 */
void ariadne_ff_heard(const Decoder *d, int32_t *channels, int32_t *rate, int32_t *samples)
{
    *channels = d->frame->ch_layout.nb_channels;
    *rate = d->frame->sample_rate;
    *samples = d->frame->nb_samples;
}

#define COPY(type, value)                                          \
    for (int i = 0; i < n; i++) {                                  \
        const type v = ((const type *)from)[(size_t)i * step + at]; \
        out[(size_t)i * ch + c] = (float)(value);                  \
    }                                                              \
    break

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
        case AV_SAMPLE_FMT_FLT: COPY(float, v);
        case AV_SAMPLE_FMT_DBL: COPY(double, v);
        case AV_SAMPLE_FMT_U8:  COPY(uint8_t, (v - 128) / 128.0f);
        case AV_SAMPLE_FMT_S16: COPY(int16_t, v / 32768.0f);
        case AV_SAMPLE_FMT_S32: COPY(int32_t, v / 2147483648.0f);
        case AV_SAMPLE_FMT_S64: COPY(int64_t, v / 9223372036854775808.0);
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

/* ---------- 拆包 ---------- */

static int pull(void *o, uint8_t *to, int want)
{
    Movie *m = o;
    const int64_t left = m->size - m->at;
    if (left <= 0)
        return AVERROR_EOF;
    if (want > left)
        want = (int)left;
    memcpy(to, m->data + m->at, want);
    m->at += want;
    moved += want;
    return want;
}

static int64_t jump(void *o, int64_t to, int whence)
{
    Movie *m = o;
    switch (whence & ~AVSEEK_FORCE) {
    case AVSEEK_SIZE: return m->size;
    case SEEK_CUR: to += m->at; break;
    case SEEK_END: to += m->size; break;
    }
    if (to < 0)
        return AVERROR(EINVAL);
    return m->at = to;
}

/* 像什么文件：返回把握（0 到 100），名字写进 name。url 只用来看扩展名。 */
int32_t ariadne_ff_probe(const uint8_t *data, size_t size, const char *url, const char **name)
{
    AVProbeData p = { 0 };
    const AVInputFormat *f;
    int score = 0;
    const size_t n = size < (1 << 20) ? size : (1 << 20);
    uint8_t *copy = av_mallocz(n + AVPROBE_PADDING_SIZE);
    if (!copy)
        return 0;
    memcpy(copy, data, n);
    p.filename = url ? url : "";
    p.buf = copy;
    p.buf_size = (int)n;
    f = av_probe_input_format3(&p, 1, &score);
    av_free(copy);
    *name = f ? f->name : NULL;
    return f ? score : 0;
}

void ariadne_ff_movie_close(Movie *m)
{
    if (!m)
        return;
    if (m->f) {
        AVIOContext *io = m->f->pb;
        avformat_close_input(&m->f);
        if (io) {
            av_freep(&io->buffer);
            avio_context_free(&io);
        }
    }
    av_packet_free(&m->packet);
    av_free(m);
}

/* 打开；deep 是要不要先解几帧，把文件头里没写的参数补上。data 在关掉以前要一直在。 */
Movie *ariadne_ff_movie(const uint8_t *data, size_t size, const char *url, int32_t deep)
{
    enum { BUFFER = 1 << 16 };
    Movie *m = av_mallocz(sizeof(*m));
    uint8_t *buf = av_malloc(BUFFER);
    AVIOContext *io = NULL;
    if (!m || !buf)
        goto fail;
    m->data = data;
    m->size = (int64_t)size;
    m->packet = av_packet_alloc();
    m->f = avformat_alloc_context();
    io = avio_alloc_context(buf, BUFFER, 0, m, pull, NULL, jump);
    if (!m->packet || !m->f || !io)
        goto fail;
    buf = NULL;
    m->f->pb = io;
    m->f->flags |= AVFMT_FLAG_CUSTOM_IO | AVFMT_FLAG_GENPTS;
    /* 出错时 avformat_open_input 自己放掉 m->f，不碰 io。 */
    if (avformat_open_input(&m->f, url ? url : "", NULL, NULL) < 0)
        goto fail;
    io = NULL;
    if (deep && avformat_find_stream_info(m->f, NULL) < 0)
        goto fail;
    return m;
fail:
    av_free(buf);
    if (io) {
        if (m && m->f)
            m->f->pb = NULL;
        av_freep(&io->buffer);
        avio_context_free(&io);
    }
    ariadne_ff_movie_close(m);
    return NULL;
}

int32_t ariadne_ff_streams(const Movie *m)
{
    return (int32_t)m->f->nb_streams;
}

/* 整个文件：多长、从哪里开始（微秒，不知道是最小的数）、叫什么格式。 */
const char *ariadne_ff_whole(const Movie *m, int64_t *length, int64_t *start)
{
    *length = m->f->duration;
    *start = m->f->start_time;
    return m->f->iformat->name;
}

/* 第 k 个标签：先是整个文件的（返回 1），再是各路的（返回第几路加 2）；没有了返回 0。 */
int32_t ariadne_ff_tag(const Movie *m, int32_t k, const char **key, const char **value)
{
    const AVDictionaryEntry *e = NULL;
    while ((e = av_dict_iterate(m->f->metadata, e)))
        if (!k--) {
            *key = e->key;
            *value = e->value;
            return 1;
        }
    for (unsigned i = 0; i < m->f->nb_streams; i++)
        for (e = NULL; (e = av_dict_iterate(m->f->streams[i]->metadata, e));)
            if (!k--) {
                *key = e->key;
                *value = e->value;
                return (int32_t)i + 2;
            }
    return 0;
}

/* 第 i 路流的参数和设置。 */
int32_t ariadne_ff_stream(const Movie *m, int32_t i, int64_t *n, const uint8_t **extra,
                          int32_t *extra_len, const char **name, const char **title)
{
    const AVStream *s;
    const AVCodecParameters *c;
    const AVCodecDescriptor *t;
    const AVPacketSideData *turn;
    enum AVCodecID id;
    if (i < 0 || i >= (int32_t)m->f->nb_streams)
        return 0;
    s = m->f->streams[i];
    c = s->codecpar;
    id = c->codec_id;
    memset(n, 0, N_COUNT * sizeof(*n));
    /* 封面不算一路画面。 */
    n[N_KIND] = s->disposition & AV_DISPOSITION_ATTACHED_PIC ? 0 :
                c->codec_type == AVMEDIA_TYPE_VIDEO ? 1 : c->codec_type == AVMEDIA_TYPE_AUDIO ? 2 : 0;
    n[N_CODEC] = c->codec_id;
    n[N_TAG] = c->codec_tag;
    n[N_FORMAT] = c->format;
    n[N_PROFILE] = c->profile;
    n[N_LEVEL] = c->level;
    n[N_FIELD] = c->field_order;
    n[N_WIDTH] = c->width;
    n[N_HEIGHT] = c->height;
    n[N_ASPECT_NUM] = s->sample_aspect_ratio.num ? s->sample_aspect_ratio.num : c->sample_aspect_ratio.num;
    n[N_ASPECT_DEN] = s->sample_aspect_ratio.num ? s->sample_aspect_ratio.den : c->sample_aspect_ratio.den;
    n[N_RANGE] = c->color_range;
    n[N_PRIMARIES] = c->color_primaries;
    n[N_TRANSFER] = c->color_trc;
    n[N_MATRIX] = c->color_space;
    n[N_CHROMA] = c->chroma_location;
    n[N_CHANNELS] = c->ch_layout.nb_channels;
    n[N_MASK] = c->ch_layout.order == AV_CHANNEL_ORDER_NATIVE ? (int64_t)c->ch_layout.u.mask : 0;
    n[N_RATE] = c->sample_rate;
    n[N_BLOCK] = c->block_align;
    n[N_BITS] = c->bits_per_coded_sample;
    n[N_RAW_BITS] = c->bits_per_raw_sample;
    n[N_FRAME] = c->frame_size;
    n[N_BITRATE] = c->bit_rate;
    n[N_BASE_NUM] = s->time_base.num;
    n[N_BASE_DEN] = s->time_base.den;
    n[N_FPS_NUM] = s->avg_frame_rate.num ? s->avg_frame_rate.num : s->r_frame_rate.num;
    n[N_FPS_DEN] = s->avg_frame_rate.num ? s->avg_frame_rate.den : s->r_frame_rate.den;
    n[N_START] = s->start_time;
    n[N_LENGTH] = s->duration;
    turn = av_packet_side_data_get(c->coded_side_data, c->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    n[N_ROTATION] = turn && turn->size >= 36 ? (int64_t)-av_display_rotation_get((const int32_t *)turn->data) : 0;
    n[N_DELAY] = c->video_delay;
    /* ffmpeg 自己写的未压缩画面：标记就是像素格式，它自己反而不认。 */
    if (c->codec_type == AVMEDIA_TYPE_VIDEO && c->codec_id == AV_CODEC_ID_NONE) {
        const enum AVPixelFormat raw = avpriv_pix_fmt_find(PIX_FMT_LIST_RAW, c->codec_tag);
        if (raw != AV_PIX_FMT_NONE) {
            n[N_CODEC] = id = AV_CODEC_ID_RAWVIDEO;
            n[N_FORMAT] = raw;
        }
    }
    n[N_KNOWN] = avcodec_find_decoder(id) != NULL;
    n[N_ID] = s->id;
    *extra = c->extradata;
    *extra_len = c->extradata_size;
    t = avcodec_descriptor_get(id);
    n[N_INTRA] = t && t->props & AV_CODEC_PROP_INTRA_ONLY;
    *name = avcodec_get_name(id);
    *title = t && t->long_name ? t->long_name : *name;
    return 1;
}

/* 不要第 i 路流：读的时候跳过，能不碰它的数据就不碰。 */
void ariadne_ff_skip(Movie *m, int32_t i)
{
    if (i >= 0 && i < (int32_t)m->f->nb_streams)
        m->f->streams[i]->discard = AVDISCARD_ALL;
}

/* 下一包；没有了返回 0。数据留到下一次调用。 */
int32_t ariadne_ff_next(Movie *m, Packet *p)
{
    size_t n;
    av_packet_unref(m->packet);
    if (av_read_frame(m->f, m->packet) < 0)
        return 0;
    moved++;
    p->stream = m->packet->stream_index;
    p->key = !!(m->packet->flags & AV_PKT_FLAG_KEY);
    p->size = m->packet->size;
    p->pts = m->packet->pts;
    p->dts = m->packet->dts;
    p->length = m->packet->duration;
    p->pos = m->packet->pos;
    p->data = m->packet->data;
    p->side = 0;
    if (av_packet_get_side_data(m->packet, AV_PKT_DATA_PALETTE, &n))
        p->side += 12 + (int32_t)n;
    if (av_packet_get_side_data(m->packet, AV_PKT_DATA_NEW_EXTRADATA, &n))
        p->side += 12 + (int32_t)n;
    return 1;
}

/* 手上这包的附加数据，正好 p->side 字节。 */
void ariadne_ff_side(const Movie *m, uint8_t *out)
{
    static const struct { enum AVPacketSideDataType kind; const char *mark; } all[] = {
        { AV_PKT_DATA_PALETTE, MARK_PALETTE }, { AV_PKT_DATA_NEW_EXTRADATA, MARK_SETUP },
    };
    for (int i = 0; i < 2; i++) {
        size_t n;
        const uint8_t *from = av_packet_get_side_data(m->packet, all[i].kind, &n);
        if (!from)
            continue;
        memcpy(out, all[i].mark, 8);
        for (int k = 0; k < 4; k++)
            out[8 + k] = (uint8_t)(n >> (8 * k));
        memcpy(out + 12, from, n);
        out += 12 + n;
    }
}

/* AVI 里的四个字母是哪种编码；0：没有这一种的解码器。 */
int32_t ariadne_ff_tagged(uint32_t tag)
{
    const struct AVCodecTag *const video[] = { avformat_get_riff_video_tags(), NULL };
    const enum AVCodecID id = av_codec_get_id(video, tag);
    return id != AV_CODEC_ID_NONE && avcodec_find_decoder(id) ? (int32_t)id : 0;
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
