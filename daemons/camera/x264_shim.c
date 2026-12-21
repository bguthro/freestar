// SPDX-License-Identifier: GPL-3.0-or-later
// The few calls into libx264 that freestar-viewd needs, so no Rust bindings crate has to follow x264's structures.
#include <stdint.h>
#include <stdlib.h>
#include <x264.h>

typedef struct {
    x264_t *enc;
    int width, height;
} fs_x264;

void *fs_x264_open(int width, int height, int fps, int kbps) {
    x264_param_t p;
    if (x264_param_default_preset(&p, "ultrafast", "zerolatency") < 0)
        return NULL;
    p.i_width = width;
    p.i_height = height;
    p.i_csp = X264_CSP_I420;
    p.i_threads = 3; // one core stays for the camera and the color work
    p.i_fps_num = fps;
    p.i_fps_den = 1;
    p.i_timebase_num = 1;
    p.i_timebase_den = 1000;
    p.i_keyint_max = fps;
    p.b_repeat_headers = 1;
    p.b_annexb = 1;
    p.rc.i_rc_method = X264_RC_ABR;
    p.rc.i_bitrate = kbps;
    p.rc.i_vbv_max_bitrate = kbps;
    p.rc.i_vbv_buffer_size = kbps;
    p.vui.b_fullrange = 1;
    p.analyse.b_transform_8x8 = 1; // High profile, as stock sends (x264 spells the member with an s: its own name, not ours)
    if (x264_param_apply_profile(&p, "high") < 0)
        return NULL;
    fs_x264 *h = malloc(sizeof *h);
    if (!h)
        return NULL;
    h->width = width;
    h->height = height;
    h->enc = x264_encoder_open(&p);
    if (!h->enc) {
        free(h);
        return NULL;
    }
    return h;
}

// The bytes of one picture's NAL units, or a negative number. The buffer is x264's until the next call.
int fs_x264_encode(void *handle, const uint8_t *i420, int64_t pts_ms, int key, const uint8_t **out, int *is_key) {
    fs_x264 *h = handle;
    x264_picture_t in, done;
    x264_nal_t *nals;
    int count;
    x264_picture_init(&in);
    in.img.i_csp = X264_CSP_I420;
    in.img.i_plane = 3;
    in.img.i_stride[0] = h->width;
    in.img.i_stride[1] = in.img.i_stride[2] = h->width / 2;
    in.img.plane[0] = (uint8_t *)i420;
    in.img.plane[1] = in.img.plane[0] + (size_t)h->width * h->height;
    in.img.plane[2] = in.img.plane[1] + (size_t)(h->width / 2) * (h->height / 2);
    in.i_pts = pts_ms;
    in.i_type = key ? X264_TYPE_IDR : X264_TYPE_AUTO;
    int n = x264_encoder_encode(h->enc, &nals, &count, &in, &done);
    if (n > 0) {
        *out = nals[0].p_payload;
        *is_key = done.b_keyframe;
    }
    return n;
}

void fs_x264_close(void *handle) {
    fs_x264 *h = handle;
    x264_encoder_close(h->enc);
    free(h);
}
