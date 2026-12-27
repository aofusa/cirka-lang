/* bench/dense/softmax in plain C (19-dense-simd.md §10): the algorithm of
 * `Std.Dense.softmaxAtOrFail` (§7.1): m = max x, e = exp(x - m) with the
 * kernel's own exp (Cephes' expf, §7.6, copied below with every product a
 * statement of its own, so that clang does not fuse it), the sum of the e
 * in f64 with the 16 partial sums of §7.2, and y = e * f32(1 / sum). The
 * results are the same bits as the kernel's. `main check` prints the
 * checksums (to 3 digits) of small sizes; any other argument measures. */
#include "../../common/common.h"

#define MAX_ARG 88.72284f
#define MIN_ARG -103.972084f
#define LOG2E 1.44269504088896340735992468100189214f
#define C1 0.6933594f
#define C2 -2.1219444e-4f
#define P0 1.9875691e-4f
#define P1 1.3981999e-3f
#define P2 8.333452e-3f
#define P3 4.1665796e-2f
#define P4 1.6666666e-1f
#define P5 0.5f

static inline float pow2(int k) { return bits_f32((uint32_t)(k + 127) << 23); }

static inline float floor_small(float v) {
    float t = (float)(int)v;
    return t > v ? t - 1.0f : t;
}

/* `cirka_kernels::math::exp_f32`. */
static float exp_f32(float x) {
    if (x != x) return x;
    if (x > MAX_ARG) return INFINITY;
    if (x < MIN_ARG) return 0.0f;
    float t = LOG2E * x;
    t = t + 0.5f;
    float n = floor_small(t);
    float nc1 = n * C1;
    float r = x - nc1;
    float nc2 = n * C2;
    r = r - nc2;
    float z = r * r;
    float p = P0;
    p = p * r;
    p = p + P1;
    p = p * r;
    p = p + P2;
    p = p * r;
    p = p + P3;
    p = p * r;
    p = p + P4;
    p = p * r;
    p = p + P5;
    p = p * z;
    p = p + r;
    p = p + 1.0f;
    int ni = (int)n;
    int n1 = ni / 2;
    float q = p * pow2(n1);
    return q * pow2(ni - n1);
}

static void softmax(const float *x, float *y, int64_t n) {
    float max = -INFINITY;
    for (int64_t i = 0; i < n; i++)
        if (x[i] > max) max = x[i];
    double s[16] = {0};
    for (int64_t i = 0; i < n; i++) {
        float e = exp_f32(x[i] - max);
        y[i] = e;
        s[i & 15] += (double)e;
    }
    float inv = (float)(1.0 / reduce16_f64(s));
    for (int64_t i = 0; i < n; i++) y[i] = y[i] * inv;
}

typedef struct {
    const float *x;
    int64_t n;
} ctx_t;

static void *run(void *p, int64_t calls) {
    ctx_t *c = p;
    float *y = alloc_or_die((size_t)c->n * sizeof(float));
    for (int64_t r = 0; r < calls; r++) {
        keep(c->x);
        softmax(c->x, y, c->n);
        keep(y);
    }
    return y;
}

/* The checksum of the output `y` of `run`, which it frees. */
static int64_t sum_y(void *p, void *out) {
    ctx_t *c = p;
    int64_t s = checksum(out, c->n, 1000.0);
    free(out);
    return s;
}

int main(int argc, char **argv) {
    int check = check_mode(argc, argv);
    const int64_t check_sizes[] = {20, 100};
    const int64_t bench_sizes[] = {256, 4096, 32000};
    int count = check ? 2 : 3;
    for (int k = 0; k < count; k++) {
        int64_t n = check ? check_sizes[k] : bench_sizes[k];
        ctx_t c = {input(n, 0), n};
        if (check) {
            printf("softmax n=%lld sum=%lld\n", (long long)n, (long long)sum_y(&c, run(&c, 1)));
        } else {
            char size[32];
            snprintf(size, sizeof size, "%lld", (long long)n);
            measure("softmax", size, 0, "plain", 1, run, sum_y, &c);
        }
        free((void *)c.x);
    }
    return 0;
}
