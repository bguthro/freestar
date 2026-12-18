// SPDX-License-Identifier: GPL-3.0-or-later
// Probe for the hardware H.264 encoder (docs/superpowers/plans/2026-12-18-hardware-encoder.md, Task 3).
//   spike WIDTH HEIGHT FRAMES KBPS OUT.h264
// Opens Rockchip MPP as an H.264 encoder, feeds generated I420 pictures (a gradient with a moving bar, 8 distinct ones used in turn so
// the generator does not count), writes Annex B to OUT and prints frames a second, CPU time, bit rate and the SoC temperature.
// Exit 0 on success, 2 when MPP cannot be opened or buffers cannot be had (the failing call is named on stderr), 1 otherwise.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/resource.h>
#include "rk_mpi.h"

#define NPICS 8
#define ALIGN(x, a) (((x) + (a) - 1) & ~((a) - 1))

static double now(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static double cpu(void)
{
    struct rusage r;
    getrusage(RUSAGE_SELF, &r);
    return r.ru_utime.tv_sec + r.ru_stime.tv_sec + (r.ru_utime.tv_usec + r.ru_stime.tv_usec) / 1e6;
}

static double temp(void)
{
    double t = -1;
    FILE *f = fopen("/sys/class/thermal/thermal_zone0/temp", "r");
    if (f) {
        int m;
        if (fscanf(f, "%d", &m) == 1)
            t = m / 1000.0;
        fclose(f);
    }
    return t;
}

static int fail(const char *call, int ret)
{
    fprintf(stderr, "spike: %s failed (%d)\n", call, ret);
    return 2;
}

// One I420 picture into a strided buffer: luma gradient, a bar at `bar`, flat chroma that drifts with `n`.
static void paint(unsigned char *p, int w, int h, int hs, int vs, int n)
{
    int bar = (n * 97) % w;
    for (int y = 0; y < h; y++)
        for (int x = 0; x < w; x++)
            p[y * hs + x] = (x + y + n * 8) & 0xff;
    for (int y = 0; y < h; y++)
        for (int x = bar; x < bar + 16 && x < w; x++)
            p[y * hs + x] = 235;
    unsigned char *u = p + hs * vs, *v = u + (hs / 2) * (vs / 2);
    for (int y = 0; y < h / 2; y++)
        for (int x = 0; x < w / 2; x++) {
            u[y * (hs / 2) + x] = 100 + (n * 5) % 40 + (x >> 6);
            v[y * (hs / 2) + x] = 150 - (n * 3) % 30 + (y >> 6);
        }
}

int main(int argc, char **argv)
{
    if (argc != 6) {
        fprintf(stderr, "usage: spike WIDTH HEIGHT FRAMES KBPS OUT.h264\n");
        return 1;
    }
    int w = atoi(argv[1]), h = atoi(argv[2]), frames = atoi(argv[3]), kbps = atoi(argv[4]);
    int hs = ALIGN(w, 16), vs = ALIGN(h, 16);
    size_t size = (size_t)hs * vs * 3 / 2;
    FILE *out = fopen(argv[5], "wb");
    if (!out)
        return 1;

    MppCtx ctx = NULL;
    MppApi *mpi = NULL;
    int ret = mpp_create(&ctx, &mpi);
    if (ret)
        return fail("mpp_create", ret);
    if ((ret = mpp_init(ctx, MPP_CTX_ENC, MPP_VIDEO_CodingAVC)))
        return fail("mpp_init (encoder, AVC)", ret);

    MppEncCfg cfg = NULL;
    if ((ret = mpp_enc_cfg_init(&cfg)))
        return fail("mpp_enc_cfg_init", ret);
    mpi->control(ctx, MPP_ENC_GET_CFG, cfg);
    mpp_enc_cfg_set_s32(cfg, "prep:width", w);
    mpp_enc_cfg_set_s32(cfg, "prep:height", h);
    mpp_enc_cfg_set_s32(cfg, "prep:hor_stride", hs);
    mpp_enc_cfg_set_s32(cfg, "prep:ver_stride", vs);
    mpp_enc_cfg_set_s32(cfg, "prep:format", MPP_FMT_YUV420P);
    mpp_enc_cfg_set_s32(cfg, "rc:mode", MPP_ENC_RC_MODE_CBR);
    mpp_enc_cfg_set_s32(cfg, "rc:bps_target", kbps * 1000);
    mpp_enc_cfg_set_s32(cfg, "rc:bps_max", kbps * 1500);
    mpp_enc_cfg_set_s32(cfg, "rc:bps_min", kbps * 500);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_in_flex", 0);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_in_num", 30);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_in_denom", 1);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_out_flex", 0);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_out_num", 30);
    mpp_enc_cfg_set_s32(cfg, "rc:fps_out_denom", 1);
    mpp_enc_cfg_set_s32(cfg, "rc:gop", 30);
    mpp_enc_cfg_set_s32(cfg, "codec:type", MPP_VIDEO_CodingAVC);
    mpp_enc_cfg_set_s32(cfg, "h264:profile", 100);
    mpp_enc_cfg_set_s32(cfg, "h264:level", 41);
    mpp_enc_cfg_set_s32(cfg, "h264:cabac_en", 1);
    mpp_enc_cfg_set_s32(cfg, "h264:cabac_idc", 0);
    mpp_enc_cfg_set_s32(cfg, "h264:trans8x8", 1);
    if ((ret = mpi->control(ctx, MPP_ENC_SET_CFG, cfg)))
        return fail("MPP_ENC_SET_CFG", ret);
    MppEncHeaderMode mode = MPP_ENC_HEADER_MODE_EACH_IDR;
    if ((ret = mpi->control(ctx, MPP_ENC_SET_HEADER_MODE, &mode)))
        return fail("MPP_ENC_SET_HEADER_MODE", ret);

    MppBufferGroup grp = NULL;
    if ((ret = mpp_buffer_group_get_internal(&grp, (MppBufferType)(MPP_BUFFER_TYPE_DRM | MPP_BUFFER_FLAGS_CACHABLE))))
        return fail("mpp_buffer_group_get_internal (DRM)", ret);
    MppBuffer pics[NPICS];
    for (int i = 0; i < NPICS; i++) {
        if ((ret = mpp_buffer_get(grp, &pics[i], size)))
            return fail("mpp_buffer_get", ret);
        paint(mpp_buffer_get_ptr(pics[i]), w, h, hs, vs, i);
    }

    double t0 = now(), c0 = cpu(), temp0 = temp();
    long bytes = 0;
    int packets = 0, keys = 0;
    for (int n = 0; n < frames; n++) {
        MppFrame frame = NULL;
        mpp_frame_init(&frame);
        mpp_frame_set_width(frame, w);
        mpp_frame_set_height(frame, h);
        mpp_frame_set_hor_stride(frame, hs);
        mpp_frame_set_ver_stride(frame, vs);
        mpp_frame_set_fmt(frame, MPP_FMT_YUV420P);
        mpp_frame_set_buffer(frame, pics[n % NPICS]);
        mpp_frame_set_pts(frame, n * 33);
        if ((ret = mpi->encode_put_frame(ctx, frame)))
            return fail("encode_put_frame", ret);
        mpp_frame_deinit(&frame);
        MppPacket pkt = NULL;
        for (int spin = 0; !pkt && spin < 2000; spin++) {
            ret = mpi->encode_get_packet(ctx, &pkt);
            if (ret)
                return fail("encode_get_packet", ret);
            if (!pkt)
                nanosleep(&(struct timespec){0, 500000}, NULL);
        }
        if (!pkt) {
            fprintf(stderr, "spike: no packet for frame %d\n", n);
            return 1;
        }
        size_t len = mpp_packet_get_length(pkt);
        unsigned char *p = mpp_packet_get_pos(pkt);
        fwrite(p, 1, len, out);
        bytes += (long)len;
        packets++;
        for (size_t i = 0; i + 4 < len && i < 512; i++)
            if (p[i] == 0 && p[i + 1] == 0 && p[i + 2] == 0 && p[i + 3] == 1 && (p[i + 4] & 0x1f) == 5) {
                keys++;
                break;
            }
        mpp_packet_deinit(&pkt);
    }
    double dt = now() - t0, dc = cpu() - c0;
    fclose(out);
    printf("%dx%d: %d pictures in %.2f s = %.1f fps; cpu %.2f s (%.0f%% of one core); %.0f kbit/s; key pictures %d; temp %.1f -> %.1f C\n", w, h,
           packets, dt, packets / dt, dc, 100 * dc / dt, bytes * 8 / dt / 1000, keys, temp0, temp());
    mpp_buffer_group_put(grp);
    mpi->reset(ctx);
    mpp_destroy(ctx);
    return 0;
}
