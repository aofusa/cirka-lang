/* The panic boundary (FEAT-1041): demo_fail panics, so the process prints
 * a message and aborts. Reaching the end of main is a failure. */
#include <stdio.h>

#include "panic.h"

int main(void) {
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    long long r = (long long)demo_fail(1);
    printf("unreachable: %lld\n", r);
    return 3;
}
