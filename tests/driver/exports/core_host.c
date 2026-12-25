/* A C host of exports whose Core handlers raise (FEAT-0313, ADR-248,
 * tests/driver.rs): `raise_h` raises for a negative argument; `guard_h`
 * (built with -DWITH_GUARD, in the unwinding mode) catches that inside
 * and raises past its catch above 100. With `raise` or `guard`, the
 * exception must abort with the export's message, never return into C. */
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "cirka_lib.h"

int64_t raise_h(int64_t n);
#ifdef WITH_GUARD
int64_t guard_h(int64_t n);
#endif

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "";
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    if (strcmp(mode, "raise") == 0) {
        printf("%lld\n", (long long)raise_h(-1));
        return 0;
    }
#ifdef WITH_GUARD
    if (strcmp(mode, "guard") == 0) {
        printf("%lld\n", (long long)guard_h(200));
        return 0;
    }
    if (guard_h(5) != 5 || guard_h(-3) != -1) {
        return 1;
    }
#endif
    if (raise_h(5) != 5) {
        return 1;
    }
    printf("ok\n");
    return cirka_rt_shutdown() == CIRKA_RT_OK ? 0 : 1;
}
