/* bench/dense/sgemm in plain C (19-dense-simd.md §10): C = A B for square
 * f32 matrices in the form of BLIS, the algorithm of `Std.Dense.gemmOrFail`
 * (§7.4): C in blocks of NC columns, k in blocks of KC, A in blocks of MC
 * rows; the blocks of B and A packed into strips of NR columns and MR rows
 * (zeros past the edges), and an MR x NR micro-kernel of plain loops over
 * an array of accumulators. The work space is allocated zeroed on each
 * call, as the runtime does. `main check` prints the checksums of small
 * sizes; any other argument measures. */
#include "../../common/common.h"

enum { MR = 6, NR = 16, KC = 256, MC = 168, NC = 4080 };

static int64_t min64(int64_t a, int64_t b) { return a < b ? a : b; }

static int64_t round_up(int64_t v, int64_t m) { return (v + m - 1) / m * m; }

/* Rows pc .. pc + kc and columns jc .. jc + nc of B in strips of NR
 * columns, zeros past nc. */
static void pack_b(const float *b, int64_t ldb, int64_t pc, int64_t jc, int64_t kc, int64_t nc,
                   float *bp) {
    for (int64_t j0 = 0, s = 0; j0 < nc; j0 += NR, s++) {
        int64_t w = min64(NR, nc - j0);
        float *strip = bp + s * kc * NR;
        for (int64_t p = 0; p < kc; p++) {
            const float *src = b + (pc + p) * ldb + jc + j0;
            float *row = strip + p * NR;
            for (int64_t col = 0; col < NR; col++) row[col] = col < w ? src[col] : 0.0f;
        }
    }
}

/* Rows ic .. ic + mc and columns pc .. pc + kc of A in strips of MR rows,
 * zeros past mc. */
static void pack_a(const float *a, int64_t lda, int64_t ic, int64_t pc, int64_t mc, int64_t kc,
                   float *ap) {
    for (int64_t i0 = 0, s = 0; i0 < mc; i0 += MR, s++) {
        int64_t h = min64(MR, mc - i0);
        float *strip = ap + s * kc * MR;
        for (int64_t p = 0; p < kc; p++)
            for (int64_t r = 0; r < MR; r++)
                strip[p * MR + r] = r < h ? a[(ic + i0 + r) * lda + pc + p] : 0.0f;
    }
}

/* The MR x NR micro-kernel: the sums over one block of k, each from 0 in
 * the order of k. */
static void micro(const float *ap, const float *bp, int64_t kc, float c[MR][NR]) {
    for (int r = 0; r < MR; r++)
        for (int j = 0; j < NR; j++) c[r][j] = 0.0f;
    for (int64_t p = 0; p < kc; p++) {
        const float *a = ap + p * MR;
        const float *b = bp + p * NR;
        for (int r = 0; r < MR; r++)
            for (int j = 0; j < NR; j++) c[r][j] += a[r] * b[j];
    }
}

/* Adds a tile to C: c = alpha s + beta c on the first block of k (alpha s
 * when beta is 0), c = c + alpha s on the others; only the part inside C. */
static void update(float *c, int64_t ldc, int64_t i0, int64_t j0, int64_t rows, int64_t cols,
                   float tile[MR][NR], int first, float alpha, float beta) {
    for (int64_t r = 0; r < rows; r++)
        for (int64_t j = 0; j < cols; j++) {
            float *at = c + (i0 + r) * ldc + j0 + j;
            float s = tile[r][j];
            if (first && beta == 0.0f)
                *at = alpha * s;
            else if (first)
                *at = alpha * s + beta * *at;
            else
                *at = *at + alpha * s;
        }
}

/* C = alpha A B + beta C for row-major m x k A and k x n B (k > 0). */
static void sgemm(int64_t m, int64_t n, int64_t k, float alpha, const float *a, int64_t lda,
                  const float *b, int64_t ldb, float beta, float *c, int64_t ldc) {
    int64_t kc_max = min64(k, KC);
    int64_t a_len = round_up(min64(m, MC), MR) * kc_max;
    int64_t b_len = round_up(min64(n, NC), NR) * kc_max;
    float *ap = alloc_or_die((size_t)(a_len + b_len) * sizeof(float));
    float *bp = ap + a_len;
    float tile[MR][NR];
    for (int64_t jc = 0; jc < n; jc += NC) {
        int64_t nc = min64(NC, n - jc);
        for (int64_t pc = 0; pc < k; pc += KC) {
            int64_t kc = min64(KC, k - pc);
            pack_b(b, ldb, pc, jc, kc, nc, bp);
            for (int64_t ic = 0; ic < m; ic += MC) {
                int64_t mc = min64(MC, m - ic);
                pack_a(a, lda, ic, pc, mc, kc, ap);
                for (int64_t jr = 0; jr < nc; jr += NR)
                    for (int64_t ir = 0; ir < mc; ir += MR) {
                        micro(ap + ir / MR * kc * MR, bp + jr / NR * kc * NR, kc, tile);
                        update(c, ldc, ic + ir, jc + jr, min64(MR, mc - ir), min64(NR, nc - jr),
                               tile, pc == 0, alpha, beta);
                    }
            }
        }
    }
    free(ap);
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
        sgemm(n, n, n, 1.0f, x->a, n, x->b, n, 0.0f, c, n);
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
            measure("sgemm", size, 2 * n * n * n, "plain", 1, run, sum_c, &x);
        }
        free((void *)x.a);
        free((void *)x.b);
    }
    return 0;
}
