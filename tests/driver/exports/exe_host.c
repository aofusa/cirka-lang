/* Linked into tests/driver/exports/exe.cirka (FEAT-0313, ADR-249): calls
 * the export `add` on a thread that C starts. */
#include <pthread.h>
#include <stdint.h>

int64_t add(int64_t a, int64_t b);

static void *call_add(void *arg) {
    int64_t *n = arg;
    *n = add(*n, *n);
    return NULL;
}

int64_t host_thread_call(int64_t n) {
    pthread_t t;
    if (pthread_create(&t, NULL, call_add, &n) != 0) {
        return -1;
    }
    pthread_join(t, NULL);
    return n;
}
