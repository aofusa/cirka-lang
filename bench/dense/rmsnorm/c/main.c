/* bench/dense/rmsnorm in plain C (19-dense-simd.md §10): the algorithm of
 * `Std.Dense.rmsnormAtOrFail` (§7.1): the sum of the squares in f64 with the
 * 16 partial sums of §7.2 (each square is exact, so a fused multiply-add
 * gives the same sum), mean = f32(sum / n), s = 1 / sqrtf(mean + eps) and
 * y = (x s) w. The results are the same bits as the kernel's. `main check`
 * prints the checksums (to 3 digits) of small sizes; any other argument
 * measures. */
#include "../../common/common.h"

static void rmsnorm(const float *x, const float *w, float eps, float *y, int64_t n) {
    double s[16] = {0};
    int64_t full = n / 16 * 16;
    for (int64_t i = 0; i < full; i += 16)
        for (int k = 0; k < 16; k++) {
            double v = x[i + k];
            s[k] += v * v;
        }
    for (int64_t i = full; i < n; i++) {
        double v = x[i];
        s[i & 15] += v * v;
    }
    float mean = (float)(reduce16_f64(s) / (double)n);
    float scale = 1.0f / sqrtf(mean + eps);
    for (int64_t i = 0; i < n; i++) {
        float t = x[i] * scale;
        y[i] = t * w[i];
    }
}

typedef struct {
    const float *x, *w;
    int64_t n;
} ctx_t;

static void *run(void *p, int64_t calls) {
    ctx_t *c = p;
    float *y = alloc_or_die((size_t)c->n * sizeof(float));
    /* The epsilon, rounded from the `Float` the CirkaLang program passes. */
    float eps = (float)0.00001;
    for (int64_t r = 0; r < calls; r++) {
        keep(c->x);
        keep(c->w);
        rmsnorm(c->x, c->w, eps, y, c->n);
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
        ctx_t c = {input(n, 2), input(n, 4), n};
        if (check) {
            printf("rmsnorm n=%lld sum=%lld\n", (long long)n, (long long)sum_y(&c, run(&c, 1)));
        } else {
            char size[32];
            snprintf(size, sizeof size, "%lld", (long long)n);
            measure("rmsnorm", size, 0, "plain", 1, run, sum_y, &c);
        }
        free((void *)c.x);
        free((void *)c.w);
    }
    return 0;
}
