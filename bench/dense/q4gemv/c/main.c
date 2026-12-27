/* bench/dense/q4gemv in plain C (19-dense-simd.md §10): y = W x with Q4_0
 * weights. Each call quantizes the activations to Q8_0 and takes GGML's
 * generic dot product per row, the algorithm of `Std.Dense.quantize` and
 * `Std.Dense.gemvQOrFail`. `main check` prints the checksums of small
 * sizes; any other argument measures. */
#include "../../common/common.h"

typedef struct {
    const block_q4_0 *w;
    const float *x;
    int64_t rows, cols;
} ctx_t;

/* The weights: `rows x cols` values of the stream 2, quantized. */
static block_q4_0 *weights(int64_t rows, int64_t cols) {
    float *f = input(rows * cols, 2);
    block_q4_0 *w = alloc_or_die((size_t)(rows * cols / 32) * sizeof(block_q4_0));
    quantize_q4_0(f, w, rows * cols);
    free(f);
    return w;
}

static void gemv(const block_q4_0 *w, int64_t rows, int64_t cols, const float *x, float *y) {
    int64_t nb = cols / 32;
    block_q8_0 *xq = alloc_or_die((size_t)nb * sizeof(block_q8_0));
    quantize_q8_0(x, xq, cols);
    for (int64_t r = 0; r < rows; r++) y[r] = dot_q4_0_q8_0(w + r * nb, xq, nb);
    free(xq);
}

static void *run(void *p, int64_t calls) {
    ctx_t *c = p;
    float *y = alloc_or_die((size_t)c->rows * sizeof(float));
    for (int64_t r = 0; r < calls; r++) {
        keep(c->w);
        keep(c->x);
        gemv(c->w, c->rows, c->cols, c->x, y);
        keep(y);
    }
    return y;
}

/* The checksum of the output `y` of `run`, which it frees. */
static int64_t sum_y(void *p, void *out) {
    ctx_t *c = p;
    int64_t s = checksum(out, c->rows, 4096.0);
    free(out);
    return s;
}

int main(int argc, char **argv) {
    int check = check_mode(argc, argv);
    const int64_t check_sizes[][2] = {{2, 32}, {7, 96}};
    const int64_t bench_sizes[][2] = {{4096, 4096}, {11008, 4096}};
    for (int k = 0; k < 2; k++) {
        int64_t rows = check ? check_sizes[k][0] : bench_sizes[k][0];
        int64_t cols = check ? check_sizes[k][1] : bench_sizes[k][1];
        block_q4_0 *w = weights(rows, cols);
        float *x = alloc_or_die((size_t)cols * sizeof(float));
        for (int64_t i = 0; i < cols; i++) x[i] = act(i, 4);
        ctx_t c = {w, x, rows, cols};
        if (check) {
            printf("q4gemv %lldx%lld sum=%lld\n", (long long)rows, (long long)cols,
                   (long long)sum_y(&c, run(&c, 1)));
        } else {
            char size[64];
            snprintf(size, sizeof size, "%lldx%lld", (long long)rows, (long long)cols);
            measure("q4gemv", size, 2 * rows * cols, "plain", 1, run, sum_y, &c);
        }
        free(w);
        free(x);
    }
    return 0;
}
