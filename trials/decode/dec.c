/* A decoder that stays open. Gives the frame with a given timestamp as RGB8, the pixels `ffmpeg -vf <filter>` gives.
 * Built as a library (dec.dll: "inside") and as a helper of its own (dec.exe: requests on stdin, frames in shared memory). */
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavformat/avformat.h>
#include <libavutil/imgutils.h>
#include <libavutil/opt.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define NONE AV_NOPTS_VALUE
#define NEAR_US 3000000 /* without an index of key pictures: read on for this long rather than seek */
typedef struct {
    char *path, *filter, *formats;
    int threads, st, ended;
    AVFormatContext *f;
    AVCodecContext *c;
    AVFilterGraph *g;
    AVFilterContext *in, *out;
    AVFrame *fr, *rgb;
    AVPacket *p;
    int64_t at;          /* timestamp of the last frame decoded */
    int gw, gh, gf, gs, gr; /* what the filter was made for */
    int decoded, sought; /* of the last request */
} Dec;

static void shut(Dec *d) {
    avfilter_graph_free(&d->g);
    avcodec_free_context(&d->c);
    avformat_close_input(&d->f);
}

static int start(Dec *d) {
    AVDictionary *o = NULL;
    const AVCodec *codec = NULL;
    int r;
    shut(d);
    av_dict_set(&o, "format_whitelist", d->formats, 0);
    av_dict_set(&o, "protocol_whitelist", "file", 0);
    r = avformat_open_input(&d->f, d->path, NULL, &o);
    av_dict_free(&o);
    if (r < 0 || (r = avformat_find_stream_info(d->f, NULL)) < 0) return r;
    for (d->st = 0; d->st < (int)d->f->nb_streams && d->f->streams[d->st]->codecpar->codec_type != AVMEDIA_TYPE_VIDEO; d->st++);
    if (d->st == (int)d->f->nb_streams) return AVERROR_STREAM_NOT_FOUND;
    AVStream *s = d->f->streams[d->st];
    if (!(codec = avcodec_find_decoder(s->codecpar->codec_id))) return AVERROR_DECODER_NOT_FOUND;
    if (!(d->c = avcodec_alloc_context3(codec))) return AVERROR(ENOMEM);
    if ((r = avcodec_parameters_to_context(d->c, s->codecpar)) < 0) return r;
    d->c->pkt_timebase = s->time_base;
    d->c->thread_count = d->threads;
    for (int i = 0; i < (int)d->f->nb_streams; i++) d->f->streams[i]->discard = i == d->st ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
    d->ended = 0, d->at = NONE;
    return avcodec_open2(d->c, codec, NULL);
}

/* The next frame in display order: 1, or 0 at the end. */
static int next(Dec *d) {
    for (;;) {
        int r = avcodec_receive_frame(d->c, d->fr);
        if (r == 0) {
            d->fr->pts = d->fr->best_effort_timestamp;
            d->at = d->fr->pts, d->decoded++;
            return 1;
        }
        if (r == AVERROR_EOF) return 0;
        if (r != AVERROR(EAGAIN)) continue; /* a damaged picture: go on, as the program does */
        if (d->ended) return 0;
        r = av_read_frame(d->f, d->p);
        if (r == AVERROR(EAGAIN)) continue;
        if (r < 0) {
            d->ended = 1;
            avcodec_send_packet(d->c, NULL);
            continue;
        }
        if (d->p->stream_index == d->st) avcodec_send_packet(d->c, d->p);
        av_packet_unref(d->p);
    }
}

/* To the key picture at or before `pts`, by the arithmetic of `-copyts -seek_timestamp 1 -noaccurate_seek -ss`. */
static int seek(Dec *d, int64_t pts) {
    AVStream *s = d->f->streams[d->st];
    int64_t us = av_rescale_q_rnd(pts, s->time_base, AV_TIME_BASE_Q, AV_ROUND_DOWN);
    if (!(d->f->iformat->flags & AVFMT_SEEK_TO_PTS) && s->codecpar->video_delay) us -= 3 * AV_TIME_BASE / 23;
    d->sought++;
    int r = avformat_seek_file(d->f, -1, INT64_MIN, us, us, 0);
    if (r < 0) return r;
    avcodec_flush_buffers(d->c);
    d->ended = 0, d->at = NONE;
    return 0;
}

static int reads_on(Dec *d, int64_t pts) {
    if (d->at == NONE || d->at >= pts || d->ended) return 0;
    AVStream *s = d->f->streams[d->st];
    const AVIndexEntry *k = avformat_index_get_entry_from_timestamp(s, pts, AVSEEK_FLAG_BACKWARD);
    if (k && avformat_index_get_entries_count(s) > 1 && !(d->f->iformat->flags & AVFMT_TS_DISCONT)) return k->timestamp <= d->at;
    return av_rescale_q(pts - d->at, s->time_base, AV_TIME_BASE_Q) < NEAR_US;
}

static int convert(Dec *d, uint8_t *to, int64_t room, int *w, int *h) {
    AVFrame *f = d->fr;
    int r;
    if (!d->g || d->gw != f->width || d->gh != f->height || d->gf != f->format || d->gs != f->colorspace || d->gr != f->color_range) {
        AVFilterInOut *a = NULL, *b = NULL;
        AVBufferSrcParameters *q;
        avfilter_graph_free(&d->g);
        if (!(d->g = avfilter_graph_alloc()) || !(q = av_buffersrc_parameters_alloc())) return AVERROR(ENOMEM);
        d->g->scale_sws_opts = av_strdup("flags=bicubic");
        d->in = avfilter_graph_alloc_filter(d->g, avfilter_get_by_name("buffer"), "in");
        q->format = f->format, q->width = f->width, q->height = f->height, q->time_base = d->f->streams[d->st]->time_base;
        q->sample_aspect_ratio = f->sample_aspect_ratio, q->color_space = f->colorspace, q->color_range = f->color_range;
        r = av_buffersrc_parameters_set(d->in, q);
        av_free(q);
        if (r < 0 || (r = avfilter_init_str(d->in, NULL)) < 0) goto fail;
        if ((r = avfilter_graph_create_filter(&d->out, avfilter_get_by_name("buffersink"), "out", NULL, NULL, d->g)) < 0) goto fail;
        if ((r = avfilter_graph_parse_ptr(d->g, d->filter, &a, &b, NULL)) >= 0) {
            /* a: what the filter still wants, b: what it gives */
            if (!a || !b || a->next || b->next) r = AVERROR(EINVAL);
            else if ((r = avfilter_link(d->in, 0, a->filter_ctx, a->pad_idx)) >= 0) r = avfilter_link(b->filter_ctx, b->pad_idx, d->out, 0);
        }
        avfilter_inout_free(&a), avfilter_inout_free(&b);
        if (r < 0 || (r = avfilter_graph_config(d->g, NULL)) < 0) goto fail;
        d->gw = f->width, d->gh = f->height, d->gf = f->format, d->gs = f->colorspace, d->gr = f->color_range;
    }
    if ((r = av_buffersrc_add_frame_flags(d->in, f, AV_BUFFERSRC_FLAG_KEEP_REF)) < 0) return r;
    if ((r = av_buffersink_get_frame(d->out, d->rgb)) < 0) return r;
    *w = d->rgb->width, *h = d->rgb->height;
    if (d->rgb->format != AV_PIX_FMT_RGB24 || (int64_t)*w * *h * 3 > room) r = AVERROR(ENOSPC);
    else av_image_copy_plane(to, *w * 3, d->rgb->data[0], d->rgb->linesize[0], *w * 3, *h);
    av_frame_unref(d->rgb);
    return r < 0 ? r : 0;
fail:
    avfilter_graph_free(&d->g);
    return r;
}

__declspec(dllexport) void dec_close(Dec *d) {
    if (!d) return;
    shut(d);
    av_frame_free(&d->fr), av_frame_free(&d->rgb), av_packet_free(&d->p);
    av_free(d->path), av_free(d->filter), av_free(d->formats), av_free(d);
}

__declspec(dllexport) Dec *dec_open(const char *path, const char *filter, const char *formats, int threads, int *why) {
    Dec *d = av_mallocz(sizeof *d);
    av_log_set_level(AV_LOG_QUIET);
    d->path = av_strdup(path), d->filter = av_strdup(filter), d->formats = av_strdup(formats), d->threads = threads;
    d->fr = av_frame_alloc(), d->rgb = av_frame_alloc(), d->p = av_packet_alloc();
    if ((*why = start(d)) < 0) dec_close(d), d = NULL;
    return d;
}

/* The frame with timestamp `pts`; without one (NONE), the `nth` from the start of the file. 0, or FFmpeg's error. */
__declspec(dllexport) int dec_frame(Dec *d, int64_t pts, int64_t nth, uint8_t *to, int64_t room, int *w, int *h, int *decoded) {
    int r = 0;
    d->decoded = d->sought = 0;
    if (pts != NONE && nth > 0 && !(d->at == pts && d->fr->buf[0])) {
        if (reads_on(d, pts) || seek(d, pts) >= 0)
            while ((r = next(d)) && d->at != pts && !(d->at != NONE && d->at > pts));
        if (r && d->at == pts) goto have;
        /* It never showed: count from the start instead. */
    } else if (pts != NONE && nth > 0) goto have;
    if ((r = start(d)) < 0) return r;
    for (int64_t n = 0; n <= nth; n++)
        if (!next(d)) return AVERROR_EOF;
have:
    *decoded = d->decoded;
    return convert(d, to, room, w, h);
}

/* The `k`th frame after the last one, in display order. */
__declspec(dllexport) int dec_next(Dec *d, int k, uint8_t *to, int64_t room, int *w, int *h, int *decoded) {
    for (d->decoded = 0; k > 0; k--)
        if (!next(d)) return AVERROR_EOF;
    *decoded = d->decoded;
    return convert(d, to, room, w, h);
}

#ifdef HELPER
/* o <id> <threads> then 3 lines: path, filter, formats | f <id> <pts or -> <nth> | n <id> <k> | c <id>.
 * One line back for each: 0 or FFmpeg's error, width, height, frames decoded. */
static char *line(char *b, int n) {
    if (!fgets(b, n, stdin)) exit(0); /* the engine is gone */
    b[strcspn(b, "\r\n")] = 0;
    return b;
}
int main(int argc, char **argv) {
    static char b[70000], p[70000], f[4096], w[4096];
    static Dec *of[256];
    if (argc < 3) return 2;
    int64_t room = _atoi64(argv[2]);
    HANDLE m = OpenFileMappingA(FILE_MAP_WRITE, FALSE, argv[1]);
    uint8_t *to = m ? MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, (SIZE_T)room) : NULL;
    if (!to) return 3;
    for (;;) {
        unsigned id = 0;
        int threads = 0, r = AVERROR(EINVAL), wd = 0, ht = 0, n = 0;
        char pts[32] = "-";
        long long nth = 0;
        line(b, sizeof b);
        if (sscanf(b, "o %u %d", &id, &threads) == 2) {
            line(p, sizeof p), line(f, sizeof f), line(w, sizeof w);
            if (id < 256) dec_close(of[id]), of[id] = dec_open(p, f, w, threads, &r);
        } else if (sscanf(b, "f %u %31s %lld", &id, pts, &nth) == 3 && id < 256 && of[id]) {
            r = dec_frame(of[id], *pts == '-' && !pts[1] ? NONE : _atoi64(pts), nth, to, room, &wd, &ht, &n);
        } else if (sscanf(b, "n %u %d", &id, &threads) == 2 && id < 256 && of[id] && of[id]->fr->buf[0]) {
            r = dec_next(of[id], threads, to, room, &wd, &ht, &n);
        } else if (sscanf(b, "c %u", &id) == 1 && id < 256) dec_close(of[id]), of[id] = NULL, r = 0;
        printf("%d %d %d %d\n", r, wd, ht, n);
        fflush(stdout);
    }
}
#endif
