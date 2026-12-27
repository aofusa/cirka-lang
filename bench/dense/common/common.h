/* The parts shared by the C versions of bench/dense (19-dense-simd.md
 * §10), the same as common.rs: the inputs, the checksum, the measurement
 * and its line, the order of the sums of §7.2, f16, and GGML's Q4_0 and
 * Q8_0 blocks. Included with `#include "../../common/common.h"`.
 *
 * clang contracts `a * b + c` inside one expression into a fused
 * multiply-add (-ffp-contract=on). Where the kernel of CirkaLang rounds
 * the product and the sum separately and the result must be the same bits
 * (axpy, softmax, rmsnorm, the checksum), the product is a statement of
 * its own. */
#ifndef BENCH_DENSE_COMMON_H
#define BENCH_DENSE_COMMON_H

#define _POSIX_C_SOURCE 199309L
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

/* Keeps the compiler from dropping or hoisting work on `p`. */
static inline void keep(const void *p) { __asm__ volatile("" : : "r"(p) : "memory"); }

/* Input value `i` of the stream `s`: ((3i + s) mod 5 - 2) / 4. */
static inline float gen(int64_t i, int64_t s) { return ((float)((3 * i + s) % 5) - 2.0f) / 4.0f; }

/* Activation `i` of the stream `s` for the quantized benchmark (see
 * common.rs). */
static inline float act(int64_t i, int64_t s) {
    int64_t r = (3 * i + s) % 5;
    if (r == 0) return -127.0f / 256.0f;
    return (float)(32 * (r - 2)) / 256.0f;
}

/* `n` values of the stream `s`, or the program stops. */
static float *input(int64_t n, int64_t s) {
    float *v = malloc((size_t)(n > 0 ? n : 1) * sizeof(float));
    if (!v) {
        fprintf(stderr, "out of memory\n");
        exit(1);
    }
    for (int64_t i = 0; i < n; i++) v[i] = gen(i, s);
    return v;
}

static void *alloc_or_die(size_t bytes) {
    void *p = calloc(bytes ? bytes : 1, 1);
    if (!p) {
        fprintf(stderr, "out of memory\n");
        exit(1);
    }
    return p;
}

/* Rounds half away from zero (the same formula in every language). */
static inline int64_t rnd(double v) {
    if (v >= 0.0) return (int64_t)(v + 0.5);
    return -(int64_t)(0.5 - v);
}

/* Σ ((i mod 1009) + 1) * rnd(y[i] * scale): the checksum of an output. */
static int64_t checksum(const float *y, int64_t n, double scale) {
    int64_t acc = 0;
    for (int64_t i = 0; i < n; i++) {
        double v = (double)y[i] * scale;
        acc += (i % 1009 + 1) * rnd(v);
    }
    return acc;
}

/* Whether the program was started for the check. */
static int check_mode(int argc, char **argv) { return argc > 1 && strcmp(argv[1], "check") == 0; }

static uint64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

/* One measurement: `body` runs `calls` calls and returns the output it kept;
 * `sum` is the checksum of that output (and frees it). */
typedef void *(*body_fn)(void *ctx, int64_t calls);
typedef int64_t (*sum_fn)(void *ctx, void *out);

/* The time in ns of `body(ctx, calls)`, and the checksum of the output it
 * returns. The clock is read before the calls and right after them; the
 * checksum is computed after the second reading, so that it is not part of
 * the time (19-dense-simd.md §10.3). */
static uint64_t timed(body_fn body, sum_fn sum, void *ctx, int64_t calls, int64_t *checksum_out) {
    uint64_t t0 = now_ns();
    void *out = body(ctx, calls);
    keep(out);
    uint64_t t = now_ns() - t0;
    *checksum_out = sum(ctx, out);
    return t;
}

static int cmp_u64(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return x < y ? -1 : x > y;
}

/* Measures `body` (19-dense-simd.md §10.3) and prints the line that run.sh
 * parses: the calls doubled from `calls0` until one measurement takes at
 * least 0.2 s (`t_half` is the time of the last measurement that took
 * less, that is of half the calls; `none` when `calls0` was enough), then
 * 5 measurements of that many calls. */
static void measure(const char *bench, const char *size, int64_t flops, const char *kernel,
                    int64_t calls0, body_fn body, sum_fn sum, void *ctx) {
    int64_t calls = calls0, last_sum = 0;
    char t_half[32] = "none";
    uint64_t t;
    while ((t = timed(body, sum, ctx, calls, &last_sum)) < 200000000u) {
        snprintf(t_half, sizeof t_half, "%llu", (unsigned long long)t);
        calls *= 2;
    }
    uint64_t ts[5];
    for (int r = 0; r < 5; r++) ts[r] = timed(body, sum, ctx, calls, &last_sum);
    qsort(ts, 5, sizeof ts[0], cmp_u64);
    printf("bench=%s size=%s calls=%lld t_med=%llu t_min=%llu t_max=%llu t_half=%s flops=%lld "
           "sum=%lld kernel=%s\n",
           bench, size, (long long)calls, (unsigned long long)ts[2], (unsigned long long)ts[0],
           (unsigned long long)ts[4], t_half, (long long)flops, (long long)last_sum, kernel);
    fflush(stdout);
}

/* Combines 16 partial sums in the order of §7.2. */
static inline float reduce16_f32(float *s) {
    for (int k = 0; k < 8; k++) s[k] += s[k + 8];
    for (int k = 0; k < 4; k++) s[k] += s[k + 4];
    for (int k = 0; k < 2; k++) s[k] += s[k + 2];
    return s[0] + s[1];
}

static inline double reduce16_f64(double *s) {
    for (int k = 0; k < 8; k++) s[k] += s[k + 8];
    for (int k = 0; k < 4; k++) s[k] += s[k + 4];
    for (int k = 0; k < 2; k++) s[k] += s[k + 2];
    return s[0] + s[1];
}

static inline uint32_t f32_bits(float x) {
    uint32_t b;
    memcpy(&b, &x, sizeof b);
    return b;
}

static inline float bits_f32(uint32_t b) {
    float x;
    memcpy(&x, &b, sizeof x);
    return x;
}

/* f32 to f16, nearest even (subnormals and infinity included). */
static uint16_t f32_to_f16(float x) {
    uint32_t b = f32_bits(x);
    uint16_t sign = (uint16_t)((b >> 16) & 0x8000);
    int exp = (int)((b >> 23) & 0xff);
    uint32_t frac = b & 0x7fffff;
    if (exp == 0xff) return sign | 0x7c00 | (frac ? (uint16_t)(0x200 | (frac >> 13)) : 0);
    int e = exp - 127 + 15;
    if (e >= 31) return sign | 0x7c00;
    if (e <= 0) {
        if (e < -10) return sign;
        uint32_t m = frac | 0x800000;
        uint32_t shift = (uint32_t)(14 - e);
        uint32_t q = m >> shift;
        uint32_t rem = m & ((1u << shift) - 1);
        uint32_t half = 1u << (shift - 1);
        if (rem > half || (rem == half && (q & 1))) q++;
        return sign | (uint16_t)q;
    }
    uint32_t h = ((uint32_t)e << 10) | (frac >> 13);
    uint32_t rem = frac & 0x1fff;
    if (rem > 0x1000 || (rem == 0x1000 && (h & 1))) h++;
    return sign | (uint16_t)h;
}

/* f16 to f32, exact. */
static inline float f16_to_f32(uint16_t h) {
    uint32_t sign = ((uint32_t)h & 0x8000) << 16;
    uint32_t exp = (h >> 10) & 0x1f;
    uint32_t frac = h & 0x3ff;
    if (exp == 0) return bits_f32(f32_bits((float)frac * (1.0f / 16777216.0f)) | sign);
    if (exp == 31) return bits_f32(sign | 0x7f800000 | (frac << 13));
    return bits_f32(sign | ((exp + 112) << 23) | (frac << 13));
}

/* GGML's blocks. */
typedef struct {
    uint16_t d;
    uint8_t qs[16];
} block_q4_0;

typedef struct {
    uint16_t d;
    int8_t qs[32];
} block_q8_0;

/* `quantize_row_q4_0_ref` of GGML (19-dense-simd.md §6.3). */
static void quantize_q4_0(const float *x, block_q4_0 *y, int64_t n) {
    for (int64_t ib = 0; ib < n / 32; ib++) {
        const float *xb = x + ib * 32;
        float amax = 0.0f, max = 0.0f;
        for (int j = 0; j < 32; j++) {
            float v = xb[j];
            if (amax < fabsf(v)) {
                amax = fabsf(v);
                max = v;
            }
        }
        float d = max / -8.0f;
        float id = d != 0.0f ? 1.0f / d : 0.0f;
        y[ib].d = f32_to_f16(d);
        for (int j = 0; j < 16; j++) {
            float x0 = xb[j] * id;
            float x1 = xb[j + 16] * id;
            int8_t xi0 = (int8_t)(x0 + 8.5f);
            int8_t xi1 = (int8_t)(x1 + 8.5f);
            if (xi0 > 15) xi0 = 15;
            if (xi1 > 15) xi1 = 15;
            y[ib].qs[j] = (uint8_t)((uint8_t)xi0 | ((uint8_t)xi1 << 4));
        }
    }
}

/* `quantize_row_q8_0_ref` of GGML (19-dense-simd.md §6.3). */
static void quantize_q8_0(const float *x, block_q8_0 *y, int64_t n) {
    for (int64_t ib = 0; ib < n / 32; ib++) {
        const float *xb = x + ib * 32;
        float amax = 0.0f;
        for (int j = 0; j < 32; j++) {
            float a = fabsf(xb[j]);
            amax = amax > a ? amax : a;
        }
        float d = amax / 127.0f;
        float id = d != 0.0f ? 1.0f / d : 0.0f;
        y[ib].d = f32_to_f16(d);
        for (int j = 0; j < 32; j++) {
            float x0 = xb[j] * id;
            y[ib].qs[j] = (int8_t)roundf(x0);
        }
    }
}

/* The generic `ggml_vec_dot_q4_0_q8_0` of GGML (19-dense-simd.md §7.5). */
static float dot_q4_0_q8_0(const block_q4_0 *x, const block_q8_0 *y, int64_t nb) {
    float sumf = 0.0f;
    for (int64_t ib = 0; ib < nb; ib++) {
        int sumi0 = 0, sumi1 = 0;
        for (int j = 0; j < 16; j++) {
            int v0 = (x[ib].qs[j] & 0x0f) - 8;
            int v1 = (x[ib].qs[j] >> 4) - 8;
            sumi0 += v0 * y[ib].qs[j];
            sumi1 += v1 * y[ib].qs[j + 16];
        }
        int sumi = sumi0 + sumi1;
        sumf += (float)sumi * (f16_to_f32(x[ib].d) * f16_to_f32(y[ib].d));
    }
    return sumf;
}

#endif
