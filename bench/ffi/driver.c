/* Times calls from C into the CirkaLang exports of calls.cirka, and the same
 * calls between C functions as the baseline (FEAT-1041). Usage: driver [N].
 * Each line is the best of 5 runs of N calls, in ns per call. With
 * CIRKA_STATS=1 the runtime prints its allocation counts at the last
 * cirka_rt_shutdown; tests/ffi_examples.rs runs the driver with N and 2N and
 * requires the same counts (nothing is allocated per call). */
#define _POSIX_C_SOURCE 200809L
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#include "calls.h"

static double now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1e9 + (double)ts.tv_nsec;
}

/* The baselines have the shape of the exports. The empty asm with a memory
 * clobber and noinline keep the compiler from folding the calls. */
__attribute__((noinline)) static int64_t c_noop(int64_t x) {
    __asm__ volatile("" ::: "memory");
    return x;
}

__attribute__((noinline)) static int64_t c_add(int64_t a, int64_t b) {
    __asm__ volatile("" ::: "memory");
    return a + b;
}

__attribute__((noinline)) static int64_t c_pair_sum(const struct Pair *p) {
    __asm__ volatile("" ::: "memory");
    return p->a + p->b;
}

static struct Pair pair = {1, 2};

/* A loop whose each step calls `call`, which uses the result of the last
 * step: the calls cannot be dropped or reordered. */
#define LOOP(name, call)                         \
    static int64_t name(int64_t n) {             \
        int64_t acc = 0;                         \
        for (int64_t i = 0; i < n; i++) {        \
            acc = (call);                        \
        }                                        \
        return acc;                              \
    }

LOOP(loop_c_noop, c_noop(acc + i))
LOOP(loop_cirka_noop, ffi_noop(acc + i))
LOOP(loop_c_add, c_add(acc, i))
LOOP(loop_cirka_add, ffi_add(acc, i))
LOOP(loop_c_pair, c_pair_sum(&pair) + acc)
LOOP(loop_cirka_pair, ffi_pair_sum(&pair) + acc)

/* The sum of the results of all runs: 10 * (2 * S + 3 * N) with S = N * (N - 1) / 2
 * (the two noop and the two add loops sum 0..N-1 each, the pair loops add 3 per
 * call; 5 runs of each of the c and the cirka loop). tests/ffi_examples.rs
 * checks it, which shows that N was used and that the two sides agree. */
static int64_t sink = 0;

/* The best of 5 runs of `loop` over n calls, in ns per call. */
static double best_ns_per_call(int64_t (*loop)(int64_t), int64_t n) {
    double best = 1e300;
    for (int rep = 0; rep < 5; rep++) {
        double t0 = now_ns();
        sink += loop(n);
        double per = (now_ns() - t0) / (double)n;
        if (per < best) {
            best = per;
        }
    }
    return best;
}

static void row(const char *what, int64_t (*c_loop)(int64_t), int64_t (*cirka_loop)(int64_t),
                int64_t n) {
    double c = best_ns_per_call(c_loop, n);
    double k = best_ns_per_call(cirka_loop, n);
    printf("%-14s c -> c %8.2f ns/call   c -> cirka %8.2f ns/call   (%.2fx)\n", what, c, k,
           k / c);
}

int main(int argc, char **argv) {
    int64_t n = argc > 1 ? atoll(argv[1]) : 10000000;
    if (n <= 0) {
        fprintf(stderr, "usage: driver [N > 0]\n");
        return 2;
    }
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    row("noop", loop_c_noop, loop_cirka_noop, n);
    row("add", loop_c_add, loop_cirka_add, n);
    row("pair_sum(ptr)", loop_c_pair, loop_cirka_pair, n);
    printf("checksum %lld\n", (long long)sink);
    return cirka_rt_shutdown() == CIRKA_RT_OK ? 0 : 1;
}
