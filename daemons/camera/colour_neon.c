/* The colour stage's inner loops (view/colour.rs, develop_unscaled). The same pixels as the Rust they replaced, eight at a time with
 * NEON; the loops after the vector ones are plain C and handle the last few, or everything when there is no NEON.
 * Weights and gains are below 65536 (the Rust side checks), so the 16 x 16 bit products are exact in 32 bits. */
#include <stddef.h>
#include <stdint.h>
#ifdef __ARM_NEON
#include <arm_neon.h>
#endif

static inline uint32_t tap(uint16_t v, uint32_t floor, uint32_t weight) { return (v > floor ? v - floor : 0) * weight; }

/* Luma of one row of pictures pixels in the sensor's order: output j reads the window of rows a and b at columns j and j + 1.
 * w and f: weight and floor of a's even and odd columns, then b's. Returns the sum of the `columns` luma values written. */
uint32_t fs_luma_row(const uint16_t *a, const uint16_t *b, size_t columns, const uint32_t *w, const uint32_t *f, const uint8_t *curve, uint8_t *out) {
    uint32_t total = 0;
    size_t j = 0;
#ifdef __ARM_NEON
    uint16_t fa0[8], fa1[8], fb0[8], fb1[8], wa0[8], wa1[8], wb0[8], wb1[8];
    for (int k = 0; k < 8; k++) {
        fa0[k] = f[k & 1]; fa1[k] = f[(k & 1) ^ 1]; fb0[k] = f[2 + (k & 1)]; fb1[k] = f[2 + ((k & 1) ^ 1)];
        wa0[k] = w[k & 1]; wa1[k] = w[(k & 1) ^ 1]; wb0[k] = w[2 + (k & 1)]; wb1[k] = w[2 + ((k & 1) ^ 1)];
    }
    const uint16x8_t FA0 = vld1q_u16(fa0), FA1 = vld1q_u16(fa1), FB0 = vld1q_u16(fb0), FB1 = vld1q_u16(fb1);
    const uint16x8_t WA0 = vld1q_u16(wa0), WA1 = vld1q_u16(wa1), WB0 = vld1q_u16(wb0), WB1 = vld1q_u16(wb1);
    const uint32x4_t cap = vdupq_n_u32(1023);
    /* the loads read a[j .. j + 8] and b[j .. j + 8], and j + 8 <= columns */
    for (; j + 8 <= columns; j += 8) {
        uint16x8_t da0 = vqsubq_u16(vld1q_u16(a + j), FA0), da1 = vqsubq_u16(vld1q_u16(a + j + 1), FA1);
        uint16x8_t db0 = vqsubq_u16(vld1q_u16(b + j), FB0), db1 = vqsubq_u16(vld1q_u16(b + j + 1), FB1);
        uint32x4_t lo = vmull_u16(vget_low_u16(da0), vget_low_u16(WA0));
        lo = vmlal_u16(lo, vget_low_u16(da1), vget_low_u16(WA1));
        lo = vmlal_u16(lo, vget_low_u16(db0), vget_low_u16(WB0));
        lo = vmlal_u16(lo, vget_low_u16(db1), vget_low_u16(WB1));
        uint32x4_t hi = vmull_u16(vget_high_u16(da0), vget_high_u16(WA0));
        hi = vmlal_u16(hi, vget_high_u16(da1), vget_high_u16(WA1));
        hi = vmlal_u16(hi, vget_high_u16(db0), vget_high_u16(WB0));
        hi = vmlal_u16(hi, vget_high_u16(db1), vget_high_u16(WB1));
        lo = vminq_u32(vshrq_n_u32(lo, 16), cap);
        hi = vminq_u32(vshrq_n_u32(hi, 16), cap);
        uint16_t idx[8];
        vst1q_u16(idx, vcombine_u16(vmovn_u32(lo), vmovn_u32(hi)));
        for (int k = 0; k < 8; k++) {
            uint8_t c = curve[idx[k]];
            out[j + k] = c;
            total += c;
        }
    }
#endif
    for (; j < columns; j++) {
        size_t p = j & 1;
        uint32_t sum = tap(a[j], f[p], w[p]) + tap(a[j + 1], f[p ^ 1], w[p ^ 1]) + tap(b[j], f[2 + p], w[2 + p]) + tap(b[j + 1], f[2 + (p ^ 1)], w[2 + (p ^ 1)]);
        sum >>= 16;
        uint8_t c = curve[sum > 1023 ? 1023 : sum];
        out[j] = c;
        total += c;
    }
    return total;
}

/* Colour of one row of 2 x 2 cells of the mosaic (rows a and b, red and green on a): one u and one v value for each. level and
 * gain: the three colours' black levels and gains; chroma: the two matrix rows (u then v), three integers each, in 1/256.
 * sums[3] gets the three colours' linear values added in. */
void fs_chroma_row(const uint16_t *a, const uint16_t *b, size_t cells, const uint32_t *level, const uint32_t *gain, const int32_t *chroma, const uint8_t *curve, uint8_t *u, uint8_t *v, uint64_t *sums) {
    size_t j = 0;
#ifdef __ARM_NEON
    const uint16x8_t L0 = vdupq_n_u16(level[0]), L1 = vdupq_n_u16(level[1]), L2 = vdupq_n_u16(level[2]);
    const uint16x4_t G0 = vdup_n_u16(gain[0]), G1 = vdup_n_u16(gain[1]), G2 = vdup_n_u16(gain[2]);
    const uint32x4_t cap = vdupq_n_u32(1023);
    uint32x4_t acc_r = vdupq_n_u32(0), acc_g = vdupq_n_u32(0), acc_b = vdupq_n_u32(0);
    for (; j + 8 <= cells; j += 8) {
        uint16x8x2_t top = vld2q_u16(a + 2 * j), bottom = vld2q_u16(b + 2 * j);
        uint16x8_t r = vqsubq_u16(top.val[0], L0);
        uint16x8_t g = vhaddq_u16(vqsubq_u16(top.val[1], L1), vqsubq_u16(bottom.val[0], L1));
        uint16x8_t bl = vqsubq_u16(bottom.val[1], L2);
        acc_r = vpadalq_u16(acc_r, r);
        acc_g = vpadalq_u16(acc_g, g);
        acc_b = vpadalq_u16(acc_b, bl);
        uint16_t ir[8], ig[8], ib[8];
        vst1q_u16(ir, vcombine_u16(vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_low_u16(r), G0), 16), cap)), vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_high_u16(r), G0), 16), cap))));
        vst1q_u16(ig, vcombine_u16(vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_low_u16(g), G1), 16), cap)), vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_high_u16(g), G1), 16), cap))));
        vst1q_u16(ib, vcombine_u16(vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_low_u16(bl), G2), 16), cap)), vmovn_u32(vminq_u32(vshrq_n_u32(vmull_u16(vget_high_u16(bl), G2), 16), cap))));
        uint8_t cr[8], cg[8], cb[8];
        for (int k = 0; k < 8; k++) {
            cr[k] = curve[ir[k]];
            cg[k] = curve[ig[k]];
            cb[k] = curve[ib[k]];
        }
        int16x8_t R = vreinterpretq_s16_u16(vmovl_u8(vld1_u8(cr))), Gr = vreinterpretq_s16_u16(vmovl_u8(vld1_u8(cg))), B = vreinterpretq_s16_u16(vmovl_u8(vld1_u8(cb)));
        for (int m = 0; m < 2; m++) {
            const int32_t *c = chroma + 3 * m;
            int32x4_t lo = vmulq_n_s32(vmovl_s16(vget_low_s16(R)), c[0]);
            lo = vmlaq_n_s32(lo, vmovl_s16(vget_low_s16(Gr)), c[1]);
            lo = vmlaq_n_s32(lo, vmovl_s16(vget_low_s16(B)), c[2]);
            int32x4_t hi = vmulq_n_s32(vmovl_s16(vget_high_s16(R)), c[0]);
            hi = vmlaq_n_s32(hi, vmovl_s16(vget_high_s16(Gr)), c[1]);
            hi = vmlaq_n_s32(hi, vmovl_s16(vget_high_s16(B)), c[2]);
            const int32x4_t half = vdupq_n_s32(128);
            int16x8_t y = vcombine_s16(vqmovn_s32(vshrq_n_s32(vaddq_s32(lo, half), 8)), vqmovn_s32(vshrq_n_s32(vaddq_s32(hi, half), 8)));
            vst1_u8((m ? v : u) + j, vqmovun_s16(vaddq_s16(y, vdupq_n_s16(128))));
        }
    }
    sums[0] += (uint64_t)vgetq_lane_u32(acc_r, 0) + vgetq_lane_u32(acc_r, 1) + vgetq_lane_u32(acc_r, 2) + vgetq_lane_u32(acc_r, 3);
    sums[1] += (uint64_t)vgetq_lane_u32(acc_g, 0) + vgetq_lane_u32(acc_g, 1) + vgetq_lane_u32(acc_g, 2) + vgetq_lane_u32(acc_g, 3);
    sums[2] += (uint64_t)vgetq_lane_u32(acc_b, 0) + vgetq_lane_u32(acc_b, 1) + vgetq_lane_u32(acc_b, 2) + vgetq_lane_u32(acc_b, 3);
#endif
    for (; j < cells; j++) {
        uint32_t lin[3], idx[3];
        lin[0] = a[2 * j] > level[0] ? a[2 * j] - level[0] : 0;
        uint32_t g1 = a[2 * j + 1] > level[1] ? a[2 * j + 1] - level[1] : 0, g2 = b[2 * j] > level[1] ? b[2 * j] - level[1] : 0;
        lin[1] = (g1 + g2) / 2;
        lin[2] = b[2 * j + 1] > level[2] ? b[2 * j + 1] - level[2] : 0;
        int32_t c[3];
        for (int k = 0; k < 3; k++) {
            sums[k] += lin[k];
            idx[k] = (lin[k] * gain[k]) >> 16;
            c[k] = curve[idx[k] > 1023 ? 1023 : idx[k]];
        }
        for (int m = 0; m < 2; m++) {
            int32_t y = ((chroma[3 * m] * c[0] + chroma[3 * m + 1] * c[1] + chroma[3 * m + 2] * c[2] + 128) >> 8) + 128;
            (m ? v : u)[j] = y < 0 ? 0 : y > 255 ? 255 : (uint8_t)y;
        }
    }
}

/* The contrast stretch of one brightness about `mean`: mean + round((y - mean) * 1.2), kept in 0..255. (y - mean) * 1.2 is never
 * within 0.2 of a half, so the rounding is the exact integer one: floor((6 d + 2) / 5). */
static inline uint8_t stretch1(uint8_t y, uint8_t mean) {
    int32_t q = (6 * ((int32_t)y - mean) + 1532) / 5 - 306 + mean;
    return q < 0 ? 0 : q > 255 ? 255 : (uint8_t)q;
}

#ifdef __ARM_NEON
static inline uint8x8_t stretch8(uint8x8_t y, int16x8_t base, uint8x8_t mean) {
    int16x8_t d = vreinterpretq_s16_u16(vsubl_u8(y, mean));
    uint16x8_t x = vreinterpretq_u16_s16(vmlaq_n_s16(vdupq_n_s16(1532), d, 6));
    /* x / 5 for x below 4096: x * 13108 >> 16 */
    uint16x8_t q = vcombine_u16(vshrn_n_u32(vmull_n_u16(vget_low_u16(x), 13108), 16), vshrn_n_u32(vmull_n_u16(vget_high_u16(x), 13108), 16));
    return vqmovun_s16(vaddq_s16(vreinterpretq_s16_u16(q), base));
}
#endif

/* Turns a plane: output (row i, column c) is src[row_of[c] * src_stride + i], for `rows` rows of `cols` columns, optionally with
 * the contrast stretch about `mean` on the way. dst rows are dst_stride apart. */
void fs_turn(const uint8_t *src, size_t src_stride, const uint32_t *row_of, size_t cols, size_t rows, uint8_t *dst, size_t dst_stride, int stretch, uint8_t mean) {
    size_t i = 0;
#ifdef __ARM_NEON
    const int16x8_t base = vdupq_n_s16((int16_t)(mean - 306));
    const uint8x8_t m8 = vdup_n_u8(mean);
    for (; i + 8 <= rows; i += 8) {
        size_t c = 0;
        for (; c + 8 <= cols; c += 8) {
            uint8x8_t r[8];
            for (int k = 0; k < 8; k++) {
                r[k] = vld1_u8(src + (size_t)row_of[c + k] * src_stride + i);
                if (stretch) r[k] = stretch8(r[k], base, m8);
            }
            uint8x8x2_t t0 = vtrn_u8(r[0], r[1]), t1 = vtrn_u8(r[2], r[3]), t2 = vtrn_u8(r[4], r[5]), t3 = vtrn_u8(r[6], r[7]);
            uint16x4x2_t u0 = vtrn_u16(vreinterpret_u16_u8(t0.val[0]), vreinterpret_u16_u8(t1.val[0]));
            uint16x4x2_t u1 = vtrn_u16(vreinterpret_u16_u8(t0.val[1]), vreinterpret_u16_u8(t1.val[1]));
            uint16x4x2_t u2 = vtrn_u16(vreinterpret_u16_u8(t2.val[0]), vreinterpret_u16_u8(t3.val[0]));
            uint16x4x2_t u3 = vtrn_u16(vreinterpret_u16_u8(t2.val[1]), vreinterpret_u16_u8(t3.val[1]));
            uint32x2x2_t v0 = vtrn_u32(vreinterpret_u32_u16(u0.val[0]), vreinterpret_u32_u16(u2.val[0]));
            uint32x2x2_t v1 = vtrn_u32(vreinterpret_u32_u16(u1.val[0]), vreinterpret_u32_u16(u3.val[0]));
            uint32x2x2_t v2 = vtrn_u32(vreinterpret_u32_u16(u0.val[1]), vreinterpret_u32_u16(u2.val[1]));
            uint32x2x2_t v3 = vtrn_u32(vreinterpret_u32_u16(u1.val[1]), vreinterpret_u32_u16(u3.val[1]));
            uint8_t *d = dst + i * dst_stride + c;
            vst1_u8(d, vreinterpret_u8_u32(v0.val[0]));
            vst1_u8(d + dst_stride, vreinterpret_u8_u32(v1.val[0]));
            vst1_u8(d + 2 * dst_stride, vreinterpret_u8_u32(v2.val[0]));
            vst1_u8(d + 3 * dst_stride, vreinterpret_u8_u32(v3.val[0]));
            vst1_u8(d + 4 * dst_stride, vreinterpret_u8_u32(v0.val[1]));
            vst1_u8(d + 5 * dst_stride, vreinterpret_u8_u32(v1.val[1]));
            vst1_u8(d + 6 * dst_stride, vreinterpret_u8_u32(v2.val[1]));
            vst1_u8(d + 7 * dst_stride, vreinterpret_u8_u32(v3.val[1]));
        }
        for (; c < cols; c++) {
            for (size_t k = 0; k < 8; k++) {
                uint8_t y = src[(size_t)row_of[c] * src_stride + i + k];
                dst[(i + k) * dst_stride + c] = stretch ? stretch1(y, mean) : y;
            }
        }
    }
#endif
    for (; i < rows; i++) {
        for (size_t c = 0; c < cols; c++) {
            uint8_t y = src[(size_t)row_of[c] * src_stride + i];
            dst[i * dst_stride + c] = stretch ? stretch1(y, mean) : y;
        }
    }
}

/* Copies n bytes out of uncached memory (the camera driver's buffers). A read there costs the same whatever its size, so the source is
 * read 128 bytes at a time with one load-multiple; the tail, and a source that is not 8-byte aligned, go through memcpy. */
#include <string.h>
void fs_copy_uncached(uint8_t *dst, const uint8_t *src, size_t n) {
#if defined(__arm__) && defined(__ARM_NEON)
    if (((uintptr_t)src & 7) == 0 && ((uintptr_t)dst & 7) == 0) {
        while (n >= 128) {
            __asm__ volatile("vldm %0!, {d0-d15}\n\tvstm %1!, {d0-d15}" : "+r"(src), "+r"(dst) : : "memory", "d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11", "d12", "d13", "d14", "d15");
            n -= 128;
        }
    }
#endif
    memcpy(dst, src, n);
}
