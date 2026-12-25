/* A C host of exported functions that take and return structs and unions
 * by value (FEAT-0313, tests/driver/exports/structs.cirka). Prints "ok"
 * when every result is right. */
#include <stdio.h>

#include "cirka_lib.h"

struct Pt {
    int x, y;
};
struct Mixed {
    double w;
    long n;
};
struct Big {
    double a, b, c;
    long n;
};
union Bits {
    int i;
    float f;
};

struct Pt pt_add(struct Pt a, struct Pt b);
struct Mixed mixed_next(struct Mixed m);
struct Big big_scale(struct Big b, double k);
int pt_sum(struct Pt *p);
union Bits bits_echo(union Bits u);
int bits_int(union Bits u);

int main(void) {
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }
    struct Pt a = {1, 2}, b = {10, 20};
    struct Pt s = pt_add(a, b);
    struct Mixed m = mixed_next((struct Mixed){1.25, 41});
    struct Big g = big_scale((struct Big){1.0, 2.0, 3.0, 7}, 0.5);
    struct Pt p = {3, 4};
    union Bits u = {.i = 1234};
    union Bits e = bits_echo(u);
    if (s.x != 11 || s.y != 22 || m.w != 2.5 || m.n != 42 || g.a != 0.5 || g.b != 1.0 ||
        g.c != 1.5 || g.n != 8 || pt_sum(&p) != 7 || e.i != 1234 || bits_int(u) != 1234) {
        printf("wrong: %d %d %g %ld %g %g %g %ld %d %d\n", s.x, s.y, m.w, m.n, g.a, g.b, g.c,
               g.n, pt_sum(&p), e.i);
        return 1;
    }
    printf("ok\n");
    return cirka_rt_shutdown() == CIRKA_RT_OK ? 0 : 1;
}
