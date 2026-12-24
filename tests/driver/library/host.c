/* A C host of a Cirka library (FEAT-1040, ADR-238, tests/driver.rs): it
 * initializes and shuts the runtime down several times, from this thread
 * and from a second one, and prints "ok". */
#include <pthread.h>
#include <stdio.h>

#include "cirka_lib.h"

/* Three inits and shutdowns; NULL when every call succeeded. */
static void *cycles(void *arg) {
    (void)arg;
    for (int i = 0; i < 3; i++) {
        if (cirka_rt_init() != 0 || cirka_rt_shutdown() != 0) {
            return (void *)1;
        }
    }
    return NULL;
}

/* Runs `cycles` on a second thread; 0 when it succeeded. */
static int on_second_thread(void) {
    pthread_t t;
    void *r = (void *)1;
    if (pthread_create(&t, NULL, cycles, NULL) != 0 || pthread_join(t, &r) != 0) {
        return 1;
    }
    return r != NULL;
}

int main(void) {
    if (cirka_rt_shutdown() != -1) {
        puts("a shutdown before any init did something");
        return 1;
    }
    for (int i = 0; i < 3; i++) {
        if (cirka_rt_init() != 0 || cirka_rt_init() != 0) {
            puts("init failed");
            return 1;
        }
        if (cirka_rt_shutdown() != 0 || cirka_rt_shutdown() != 0) {
            puts("shutdown failed");
            return 1;
        }
        if (cirka_rt_shutdown() != -1) {
            puts("a shutdown too many did something");
            return 1;
        }
    }
    /* A second thread while this one holds the runtime. */
    if (cirka_rt_init() != 0 || on_second_thread() != 0 || cirka_rt_shutdown() != 0) {
        puts("second thread failed while the first held the runtime");
        return 1;
    }
    /* The second thread alone sets the runtime up and tears it down. */
    if (on_second_thread() != 0) {
        puts("second thread failed alone");
        return 1;
    }
    puts("ok");
    return 0;
}
