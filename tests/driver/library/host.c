/* A C host of a Cirka library (FEAT-1040, ADR-238, tests/driver.rs): it
 * initializes and shuts the runtime down several times, from this thread
 * and from a second one, and prints "ok".
 *
 * Compiled with -DCIRKA_STATIC for the link of `--emit=obj` with the
 * runtime's library flavour, it also calls runtime entries that read and
 * write the calling thread's block between init and shutdown (allocating
 * and releasing objects, the thread's number), and checks the address of
 * the block (`cirka_tls_addr`, ADR-237) on both threads. A `cdylib` does not
 * export these symbols, and a `staticlib` keeps them local (ADR-289): its
 * host is built without -DCIRKA_STATIC, and the same runtime entries are
 * checked through an export by `threads_host.c`.
 *
 * With the argument `leak` (static link only), it keeps one object, which
 * the debug runtime's leak report (CIRKA_LEAK_CHECK=1) must report.
 *
 * It calls `floor` itself on a value the compiler cannot know, so that the
 * host's link (`-lm` before the Cirka object or archive, BUG-0154) has a
 * libm call of the host to resolve. */
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "cirka_lib.h"

#ifdef CIRKA_STATIC
/* The runtime's entries (include/cirka_rt.h) and the module's hidden
 * address of the thread block. */
void *cirka_bytes_new(int64_t len);
void cirka_drop(void *obj);
int64_t cirka_thread_id(void);
void *cirka_tls_addr(void);

/* What a thread saw of its block. */
struct seen {
    void *block;
    int64_t id;
};

/* Allocates and releases objects, and reads the thread's number and the
 * address of its block twice; 0 when all of it is consistent. */
static int use_block(struct seen *s) {
    void *a = cirka_tls_addr();
    int64_t id = cirka_thread_id();
    for (int i = 0; i < 100; i++) {
        void *o = cirka_bytes_new(8 + i);
        if (o == NULL) {
            return 1;
        }
        cirka_drop(o);
    }
    if (a == NULL || cirka_tls_addr() != a || id <= 0 || cirka_thread_id() != id) {
        return 1;
    }
    s->block = a;
    s->id = id;
    return 0;
}
#endif

/* Three inits and shutdowns, using the block in between in a static link;
 * NULL when every call succeeded. */
static void *cycles(void *arg) {
    for (int i = 0; i < 3; i++) {
        if (cirka_rt_init() != CIRKA_RT_OK) {
            return (void *)1;
        }
#ifdef CIRKA_STATIC
        if (use_block((struct seen *)arg) != 0) {
            return (void *)1;
        }
#else
        (void)arg;
#endif
        if (cirka_rt_shutdown() != CIRKA_RT_OK) {
            return (void *)1;
        }
    }
    return NULL;
}

/* Runs `cycles` on a second thread; 0 when it succeeded. */
static int on_second_thread(void *arg) {
    pthread_t t;
    void *r = (void *)1;
    if (pthread_create(&t, NULL, cycles, arg) != 0 || pthread_join(t, &r) != 0) {
        return 1;
    }
    return r != NULL;
}

int main(int argc, char **argv) {
    /* The host's own libm call (BUG-0154): argc + 0.5 rounds down to argc. */
    if (floor((double)argc + 0.5) != (double)argc) {
        puts("floor from libm is wrong");
        return 1;
    }
#ifdef CIRKA_STATIC
    struct seen mine = {NULL, 0}, other = {NULL, 0};
    if (argc > 1 && strcmp(argv[1], "leak") == 0) {
        if (cirka_rt_init() != CIRKA_RT_OK || cirka_bytes_new(16) == NULL ||
            cirka_rt_shutdown() != CIRKA_RT_OK) {
            puts("leak: init or shutdown failed");
            return 1;
        }
        puts("ok");
        return 0;
    }
    void *arg = &mine;
    void *second = &other;
#else
    (void)argc;
    (void)argv;
    void *arg = NULL;
    void *second = NULL;
#endif
    if (cirka_rt_shutdown() != CIRKA_RT_NOT_INITIALIZED) {
        puts("a shutdown before any init did something");
        return 1;
    }
    for (int i = 0; i < 3; i++) {
        if (cirka_rt_init() != CIRKA_RT_OK || cirka_rt_init() != CIRKA_RT_OK) {
            puts("init failed");
            return 1;
        }
#ifdef CIRKA_STATIC
        if (use_block(&mine) != 0) {
            puts("the main thread's block is inconsistent");
            return 1;
        }
#endif
        if (cirka_rt_shutdown() != CIRKA_RT_OK || cirka_rt_shutdown() != CIRKA_RT_OK) {
            puts("shutdown failed");
            return 1;
        }
        if (cirka_rt_shutdown() != CIRKA_RT_NOT_INITIALIZED) {
            puts("a shutdown too many did something");
            return 1;
        }
    }
    /* A second thread while this one holds the runtime. */
    if (cirka_rt_init() != CIRKA_RT_OK || on_second_thread(second) != 0 ||
        cirka_rt_shutdown() != CIRKA_RT_OK) {
        puts("second thread failed while the first held the runtime");
        return 1;
    }
    /* The second thread alone sets the runtime up and tears it down; then
     * this one alone. */
    if (on_second_thread(second) != 0 || cycles(arg) != NULL) {
        puts("a thread alone failed");
        return 1;
    }
#ifdef CIRKA_STATIC
    if (mine.block == NULL || other.block == NULL || mine.block == other.block ||
        mine.id == other.id) {
        puts("the two threads share a block");
        return 1;
    }
#endif
    puts("ok");
    return 0;
}
