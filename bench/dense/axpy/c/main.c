/* bench/dense/axpy in plain C (19-dense-simd.md §10): y = y + alpha x with
 * the product and the sum rounded separately, the algorithm of
 * `Std.Dense.axpyAtOrFail`. A measurement calls it with alpha = 0.5 and
 * -0.5 in turn (the inputs are exact, so y comes back), from a copy of the
 * input y. `main check` prints the checksums of one call on small sizes;
 * any other argument measures. */
#include "../../common/common.h"

static void axpy(float alpha, const float *x, float *y, int64_t n) {
    for (int64_t i = 0; i < n; i++) {
        float t = alpha * x[i];
        y[i] = y[i] + t;
    }
}

typedef struct {
    const float *x, *y0;
    int64_t n;
} ctx_t;

static void *run(void *p, int64_t calls) {
    ctx_t *c = p;
    float *y = alloc_or_die((size_t)c->n * sizeof(float));
    memcpy(y, c->y0, (size_t)c->n * sizeof(float));
    for (int64_t k = 0; k < calls; k += 2) {
        keep(c->x);
        axpy(0.5f, c->x, y, c->n);
        axpy(-0.5f, c->x, y, c->n);
        keep(y);
    }
    return y;
}

/* The checksum of the output `y` of `run`, which it frees. */
static int64_t sum_y(void *p, void *out) {
    ctx_t *c = p;
    int64_t s = checksum(out, c->n, 8.0);
    free(out);
    return s;
}

int main(int argc, char **argv) {
    if (check_mode(argc, argv)) {
        const int64_t sizes[] = {7, 20, 100};
        for (int k = 0; k < 3; k++) {
            int64_t n = sizes[k];
            float *x = input(n, 1), *y = input(n, 3);
            axpy(0.5f, x, y, n);
            printf("axpy n=%lld sum=%lld\n", (long long)n, (long long)checksum(y, n, 8.0));
            free(x);
            free(y);
        }
        return 0;
    }
    const int64_t sizes[] = {16, 64, 256, 4096, 1048576};
    for (int k = 0; k < 5; k++) {
        int64_t n = sizes[k];
        ctx_t c = {input(n, 1), input(n, 3), n};
        char size[32];
        snprintf(size, sizeof size, "%lld", (long long)n);
        measure("axpy", size, 2 * n, "plain", 2, run, sum_y, &c);
        free((void *)c.x);
        free((void *)c.y0);
    }
    return 0;
}
