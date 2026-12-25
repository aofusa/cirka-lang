/* A C host of exported CirkaLang functions (FEAT-0313, ADR-248, ADR-249,
 * tests/driver.rs). Without arguments, it initializes the runtime, calls
 * the exports from two threads that each also init and shut down, and
 * prints "ok". With `uninit`, it calls an export before cirka_rt_init;
 * with `boom`, an export that panics; with `inner` and `outer`, nested
 * exports where the inner or the outer one panics: each must abort with a
 * message naming the export it leaves. */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "cirka_lib.h"

int64_t add(int64_t a, int64_t b);
int twice(int x);
double half(double x);
int64_t sum_squares(int64_t n);
int64_t boom(int64_t x);
int64_t tagged(int64_t x);
int64_t inner(int64_t n);
int64_t outer(int64_t n);
int64_t on_thread(int64_t n);

/* Called by `outer`: C between two exports. */
int64_t host_reenter(int64_t n) { return inner(n); }

/* Called on a thread the runtime started (`spawn` in `on_thread`): the
 * runtime is already there, so cirka_rt_init answers -2, and exports run. */
int64_t host_on_runtime_thread(int64_t n) {
    if (cirka_rt_init() != CIRKA_RT_ON_RUNTIME_THREAD) {
        return -1000;
    }
    return add(n, 1);
}

static void *worker(void *arg) {
    int64_t base = (int64_t)(intptr_t)arg;
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return (void *)1;
    }
    for (int64_t i = 0; i < 1000; i++) {
        if (add(i, base) != i + base || twice((int)i) != 2 * (int)i ||
            half((double)i) != (double)i / 2.0 || sum_squares(i) != i * i + i + 3 ||
            tagged(i) != i + 1 || outer(i + 1) != (i + 1) * 10 + 1) {
            return (void *)1;
        }
    }
    if (cirka_rt_shutdown() != CIRKA_RT_OK) {
        return (void *)1;
    }
    return NULL;
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "";
    if (strcmp(mode, "uninit") == 0) {
        printf("%lld\n", (long long)add(1, 2));
        return 0;
    }
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    if (strcmp(mode, "boom") == 0) {
        printf("%lld\n", (long long)boom(1));
        return 0;
    }
    if (strcmp(mode, "inner") == 0) {
        printf("%lld\n", (long long)outer(-1));
        return 0;
    }
    if (strcmp(mode, "outer") == 0) {
        printf("%lld\n", (long long)outer(0));
        return 0;
    }
    pthread_t a, b;
    void *ra = (void *)1, *rb = (void *)1;
    if (pthread_create(&a, NULL, worker, (void *)1) != 0 ||
        pthread_create(&b, NULL, worker, (void *)2) != 0) {
        return 1;
    }
    pthread_join(a, &ra);
    pthread_join(b, &rb);
    /* After a nested export returned, the outer one still works. */
    if (ra != NULL || rb != NULL || add(40, 2) != 42 || outer(4) != 41 ||
        on_thread(4) != 5 || on_thread(9) != 10) {
        return 1;
    }
    printf("ok\n");
    return cirka_rt_shutdown() == CIRKA_RT_OK ? 0 : 1;
}
