// SPDX-License-Identifier: GPL-3.0-or-later
// The few calls into Rockchip MPP that freestar-viewd needs for hardware H.264 encoding (os/mpp builds the library encoder-only).
// One picture in, one access unit out, synchronously: the same shape as x264_shim.c.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "rk_mpi.h"

#define ALIGN16(x) (((x) + 15) & ~15)

typedef struct {
    MppCtx ctx;
    MppApi *mpi;
    MppEncCfg cfg;
    MppBufferGroup grp;
    MppBuffer buf;
    int width, height, hs, vs;
    uint8_t *out; // the last access unit, valid until the next call
    size_t cap;
} fs_mpp;

void fs_mpp_close(void *handle) {
    fs_mpp *h = handle;
    if (!h)
        return;
    if (h->buf)
        mpp_buffer_put(h->buf);
    if (h->grp)
        mpp_buffer_group_put(h->grp);
    if (h->cfg)
        mpp_enc_cfg_deinit(h->cfg);
    if (h->ctx) {
        h->mpi->reset(h->ctx);
        mpp_destroy(h->ctx);
    }
    free(h->out);
    free(h);
}

void *fs_mpp_open(int width, int height, int fps, int kbps) {
    fs_mpp *h = calloc(1, sizeof *h);
    if (!h)
        return NULL;
    h->width = width;
    h->height = height;
    h->hs = ALIGN16(width);
    h->vs = ALIGN16(height);
    if (mpp_create(&h->ctx, &h->mpi) || mpp_init(h->ctx, MPP_CTX_ENC, MPP_VIDEO_CodingAVC) || mpp_enc_cfg_init(&h->cfg))
        goto fail;
    mpp_enc_cfg_set_s32(h->cfg, "prep:width", width);
    mpp_enc_cfg_set_s32(h->cfg, "prep:height", height);
    mpp_enc_cfg_set_s32(h->cfg, "prep:hor_stride", h->hs);
    mpp_enc_cfg_set_s32(h->cfg, "prep:ver_stride", h->vs);
    mpp_enc_cfg_set_s32(h->cfg, "prep:format", MPP_FMT_YUV420P);
    mpp_enc_cfg_set_s32(h->cfg, "rc:mode", MPP_ENC_RC_MODE_CBR);
    mpp_enc_cfg_set_s32(h->cfg, "rc:bps_target", kbps * 1000);
    mpp_enc_cfg_set_s32(h->cfg, "rc:bps_max", kbps * 1500);
    mpp_enc_cfg_set_s32(h->cfg, "rc:bps_min", kbps * 500);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_in_flex", 0);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_in_num", fps);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_in_denom", 1);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_out_flex", 0);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_out_num", fps);
    mpp_enc_cfg_set_s32(h->cfg, "rc:fps_out_denom", 1);
    mpp_enc_cfg_set_s32(h->cfg, "rc:gop", fps * 2); // viewd asks for a key picture every second itself; this is only the backstop
    mpp_enc_cfg_set_s32(h->cfg, "codec:type", MPP_VIDEO_CodingAVC);
    mpp_enc_cfg_set_s32(h->cfg, "h264:profile", 100); // High, as stock sends
    mpp_enc_cfg_set_s32(h->cfg, "h264:level", 41);
    mpp_enc_cfg_set_s32(h->cfg, "h264:cabac_en", 1);
    mpp_enc_cfg_set_s32(h->cfg, "h264:cabac_idc", 0);
    mpp_enc_cfg_set_s32(h->cfg, "h264:trans8x8", 1);
    if (h->mpi->control(h->ctx, MPP_ENC_SET_CFG, h->cfg))
        goto fail;
    MppEncHeaderMode mode = MPP_ENC_HEADER_MODE_EACH_IDR; // SPS and PPS before every key picture
    if (h->mpi->control(h->ctx, MPP_ENC_SET_HEADER_MODE, &mode))
        goto fail;
    if (mpp_buffer_group_get_internal(&h->grp, (MppBufferType)(MPP_BUFFER_TYPE_DRM | MPP_BUFFER_FLAGS_CACHABLE)) ||
        mpp_buffer_get(h->grp, &h->buf, (size_t)h->hs * h->vs * 3 / 2))
        goto fail;
    return h;
fail:
    fs_mpp_close(h);
    return NULL;
}

// Whether the first coded slice of the access unit is an IDR: parameter sets and SEI come before it.
static int is_idr(const uint8_t *p, size_t n) {
    for (size_t i = 0; i + 3 < n; i++) {
        if (p[i] == 0 && p[i + 1] == 0 && p[i + 2] == 1) {
            int type = p[i + 3] & 0x1f;
            if (type == 1 || type == 5)
                return type == 5;
            i += 2;
        }
    }
    return 0;
}

// The bytes of one picture's NAL units (Annex B), or a negative number. The buffer is ours until the next call.
int fs_mpp_encode(void *handle, const uint8_t *i420, int64_t pts_ms, int key, const uint8_t **out, int *is_key) {
    fs_mpp *h = handle;
    uint8_t *dst = mpp_buffer_get_ptr(h->buf);
    int w = h->width, ch = h->height / 2, cw = w / 2, chs = h->hs / 2;
    const uint8_t *src = i420;
    // The picture comes tight; the encoder wants 16-aligned strides.
    for (int y = 0; y < h->height; y++)
        memcpy(dst + (size_t)y * h->hs, src + (size_t)y * w, w);
    src += (size_t)w * h->height;
    uint8_t *u = dst + (size_t)h->hs * h->vs;
    for (int y = 0; y < ch; y++)
        memcpy(u + (size_t)y * chs, src + (size_t)y * cw, cw);
    src += (size_t)cw * ch;
    uint8_t *v = u + (size_t)chs * (h->vs / 2);
    for (int y = 0; y < ch; y++)
        memcpy(v + (size_t)y * chs, src + (size_t)y * cw, cw);

    if (key)
        h->mpi->control(h->ctx, MPP_ENC_SET_IDR_FRAME, NULL);
    MppFrame frame = NULL;
    if (mpp_frame_init(&frame))
        return -1;
    mpp_frame_set_width(frame, w);
    mpp_frame_set_height(frame, h->height);
    mpp_frame_set_hor_stride(frame, h->hs);
    mpp_frame_set_ver_stride(frame, h->vs);
    mpp_frame_set_fmt(frame, MPP_FMT_YUV420P);
    mpp_frame_set_buffer(frame, h->buf);
    mpp_frame_set_pts(frame, pts_ms);
    int ret = h->mpi->encode_put_frame(h->ctx, frame);
    mpp_frame_deinit(&frame);
    if (ret)
        return -2;

    MppPacket pkt = NULL;
    for (int spin = 0; !pkt && spin < 400; spin++) { // the encoder finishes in a few milliseconds; give up after 200
        if (h->mpi->encode_get_packet(h->ctx, &pkt))
            return -3;
        if (!pkt)
            nanosleep(&(struct timespec){0, 500000}, NULL);
    }
    if (!pkt)
        return -4;
    size_t len = mpp_packet_get_length(pkt);
    if (len > h->cap) {
        uint8_t *bigger = realloc(h->out, len);
        if (!bigger) {
            mpp_packet_deinit(&pkt);
            return -5;
        }
        h->out = bigger;
        h->cap = len;
    }
    memcpy(h->out, mpp_packet_get_pos(pkt), len);
    mpp_packet_deinit(&pkt);
    *out = h->out;
    *is_key = is_idr(h->out, len);
    return (int)len;
}
