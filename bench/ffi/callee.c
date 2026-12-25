/* The C functions that cirka_to_c.cirka calls (FEAT-1041): the same shapes
 * as the exports of calls.cirka. The empty asm keeps them from being
 * folded; they are in a library, so the Cirka program cannot see them. */
#include <stdint.h>

struct Pair {
    long a, b;
};

int64_t ffi_c_noop(int64_t x) {
    __asm__ volatile("" ::: "memory");
    return x;
}

int64_t ffi_c_add(int64_t a, int64_t b) {
    __asm__ volatile("" ::: "memory");
    return a + b;
}

int64_t ffi_c_pair_sum(const struct Pair *p) {
    __asm__ volatile("" ::: "memory");
    return p->a + p->b;
}
