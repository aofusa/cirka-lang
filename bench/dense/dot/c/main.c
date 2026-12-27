/* bench/dense/dot in plain C (19-dense-simd.md §10): the dot product of two
 * f32 vectors with the 16 partial sums of §7.2, the algorithm of
 * `Std.Dense.dotOrFail`. `main check` prints the checksums of small sizes;
 * any other argument measures. */
#include "../../common/common.h"

static float dot(const float *x, const float *y, int64_t n) {
    float s[16] = {0};
    int64_t full = n / 16 * 16;
    for (int64_t i = 0; i < full; i += 16)
        for (int k = 0; k < 16; k++) s[k] += x[i + k] * y[i + k];
    for (int64_t i = full; i < n; i++) s[i & 15] += x[i] * y[i];
    return reduce16_f32(s);
}

typedef struct {
    const float *x, *y;
    int64_t n;
    double acc; /* the sum of the results of the last `run` */
    int64_t calls;
} ctx_t;

/* `calls` calls; the sum of the results (each is exact) is kept in `ctx_t`,
 * and the checksum (`sum_acc`) is their mean times 16. */
static void *run(void *p, int64_t calls) {
    ctx_t *c = p;
    double acc = 0.0;
    for (int64_t r = 0; r < calls; r++) {
        keep(c->x);
        keep(c->y);
        acc += (double)dot(c->x, c->y, c->n);
    }
    c->acc = acc;
    c->calls = calls;
    return c;
}

static int64_t sum_acc(void *p, void *out) {
    ctx_t *c = p;
    (void)out;
    return rnd(c->acc / (double)c->calls * 16.0);
}

int main(int argc, char **argv) {
    if (check_mode(argc, argv)) {
        const int64_t sizes[] = {16, 35, 100};
        for (int k = 0; k < 3; k++) {
            int64_t n = sizes[k];
            float *x = input(n, 1), *y = input(n, 3);
            printf("dot n=%lld sum=%lld\n", (long long)n, (long long)rnd((double)dot(x, y, n) * 16.0));
            free(x);
            free(y);
        }
        return 0;
    }
    const int64_t sizes[] = {16, 64, 256, 4096, 1048576};
    for (int k = 0; k < 5; k++) {
        int64_t n = sizes[k];
        ctx_t c = {input(n, 1), input(n, 3), n, 0.0, 0};
        char size[32];
        snprintf(size, sizeof size, "%lld", (long long)n);
        measure("dot", size, 2 * n, "plain", 1, run, sum_acc, &c);
        free((void *)c.x);
        free((void *)c.y);
    }
    return 0;
}
