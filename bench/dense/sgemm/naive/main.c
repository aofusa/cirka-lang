/* bench/dense/sgemm as the naive triple loop in the order i-k-j, in C
 * (19-dense-simd.md §10.2, recorded only): a measure of what the blocks of
 * c/main.c gain. The inputs and the lines are those of c/main.c. */
#include "../../common/common.h"

static void sgemm_naive(int64_t n, const float *a, const float *b, float *c) {
    memset(c, 0, (size_t)(n * n) * sizeof(float));
    for (int64_t i = 0; i < n; i++)
        for (int64_t k = 0; k < n; k++) {
            float aik = a[i * n + k];
            for (int64_t j = 0; j < n; j++) c[i * n + j] += aik * b[k * n + j];
        }
}

typedef struct {
    const float *a, *b;
    int64_t n;
} ctx_t;

static void *run(void *p, int64_t calls) {
    ctx_t *x = p;
    int64_t n = x->n;
    float *c = alloc_or_die((size_t)(n * n) * sizeof(float));
    for (int64_t r = 0; r < calls; r++) {
        keep(x->a);
        keep(x->b);
        sgemm_naive(n, x->a, x->b, c);
        keep(c);
    }
    return c;
}

/* The checksum of the output `C` of `run`, which it frees. */
static int64_t sum_c(void *p, void *out) {
    ctx_t *x = p;
    int64_t s = checksum(out, x->n * x->n, 16.0);
    free(out);
    return s;
}

int main(int argc, char **argv) {
    int check = check_mode(argc, argv);
    const int64_t check_sizes[] = {23, 263};
    const int64_t bench_sizes[] = {64, 256, 512, 1024};
    int count = check ? 2 : 4;
    for (int k = 0; k < count; k++) {
        int64_t n = check ? check_sizes[k] : bench_sizes[k];
        ctx_t x = {input(n * n, 1), input(n * n, 2), n};
        if (check) {
            printf("sgemm n=%lld sum=%lld\n", (long long)n, (long long)sum_c(&x, run(&x, 1)));
        } else {
            char size[32];
            snprintf(size, sizeof size, "%lld", (long long)n);
            measure("sgemm", size, 2 * n * n * n, "naive", 1, run, sum_c, &x);
        }
        free((void *)x.a);
        free((void *)x.b);
    }
    return 0;
}
