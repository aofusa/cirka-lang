/* A C host whose own threads run an exported Cirka function (FEAT-1040,
 * ADR-238, tests/driver.rs: `library_host_threads_run_exports`).
 *
 * Cycle 1: after cirka_rt_init, two host threads call `work` (threads.cirka)
 * at once, CALLS times each; it allocates and frees a list and returns the
 * thread's number, kept in the thread's block of the runtime. Within a
 * thread the number stays the same (the block does not change), and the two
 * threads see different numbers (each has its own block). This thread runs
 * no Cirka code in the cycle. The host joins the threads, then shuts down.
 *
 * Cycle 2: this thread alone initializes, calls `work` once and shuts down.
 *
 * It prints "ok". With CIRKA_STATS=1, each shutdown prints the statistics
 * of its own cycle: the first one counts the allocations of the two ended
 * threads (their end hook, 05-runtime.md §7.1), the second one only its
 * own call. */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>

#include "cirka_lib.h"

int64_t work(int64_t n);

/* Calls per thread in cycle 1, and the length of each list. */
#define CALLS 1000
#define LEN 100

/* What a thread saw: its number, and whether every call agreed. */
struct seen {
    int64_t id;
    int ok;
};

/* Both threads hold their blocks at the same time. */
static pthread_barrier_t both;

static void *worker(void *arg) {
    struct seen *s = arg;
    int64_t id = work(LEN);
    int ok = id > 0;
    pthread_barrier_wait(&both);
    for (int i = 1; i < CALLS; i++) {
        if (work(LEN) != id) {
            ok = 0;
        }
    }
    s->id = id;
    s->ok = ok;
    return NULL;
}

int main(void) {
    struct seen a = {0, 0}, b = {0, 0};
    pthread_t ta, tb;
    if (cirka_rt_init() != CIRKA_RT_OK) {
        puts("init failed");
        return 1;
    }
    if (pthread_barrier_init(&both, NULL, 2) != 0 ||
        pthread_create(&ta, NULL, worker, &a) != 0 ||
        pthread_create(&tb, NULL, worker, &b) != 0) {
        puts("cannot start the threads");
        return 1;
    }
    if (pthread_join(ta, NULL) != 0 || pthread_join(tb, NULL) != 0) {
        puts("cannot join the threads");
        return 1;
    }
    pthread_barrier_destroy(&both);
    if (!a.ok || !b.ok) {
        puts("a thread's block changed between calls");
        return 1;
    }
    if (a.id == b.id) {
        puts("the two threads share a block");
        return 1;
    }
    if (cirka_rt_shutdown() != CIRKA_RT_OK) {
        puts("the first shutdown failed");
        return 1;
    }
    if (cirka_rt_init() != CIRKA_RT_OK) {
        puts("the second init failed");
        return 1;
    }
    int64_t me = work(LEN);
    if (me <= 0 || me == a.id || me == b.id) {
        puts("this thread's block is another thread's");
        return 1;
    }
    if (cirka_rt_shutdown() != CIRKA_RT_OK) {
        puts("the second shutdown failed");
        return 1;
    }
    puts("ok");
    return 0;
}
