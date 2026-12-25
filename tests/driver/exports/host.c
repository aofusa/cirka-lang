/* A C host of exported CirkaLang functions (FEAT-0313, ADR-248, ADR-249,
 * tests/driver.rs). Without arguments, it initializes the runtime, calls
 * the exports from two threads that each also init and shut down, and
 * prints "ok". With `uninit`, it calls an export before cirka_rt_init;
 * with `boom`, an export that panics: both must abort with a message. */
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

static void *worker(void *arg) {
    int64_t base = (int64_t)(intptr_t)arg;
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return (void *)1;
    }
    for (int64_t i = 0; i < 1000; i++) {
        if (add(i, base) != i + base || twice((int)i) != 2 * (int)i ||
            half((double)i) != (double)i / 2.0 || sum_squares(i) != i * i + i + 3) {
            return (void *)1;
        }
    }
    if (cirka_rt_shutdown() != CIRKA_RT_OK) {
        return (void *)1;
    }
    return NULL;
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "uninit") == 0) {
        printf("%lld\n", (long long)add(1, 2));
        return 0;
    }
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    if (argc > 1 && strcmp(argv[1], "boom") == 0) {
        printf("%lld\n", (long long)boom(1));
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
    if (ra != NULL || rb != NULL || add(40, 2) != 42) {
        return 1;
    }
    printf("ok\n");
    return cirka_rt_shutdown() == CIRKA_RT_OK ? 0 : 1;
}
