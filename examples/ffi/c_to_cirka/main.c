/* A C program that calls the CirkaLang library demo.cirka (FEAT-1041).
 * demo.h is written by `cirka build --emit-header`. The program prints what
 * the exports return and exits with 0 when every check holds and
 * cirka_rt_shutdown reports success. */
#include <stdio.h>

#include "demo.h"

static int failures = 0;

#define CHECK(cond)                                                          \
    do {                                                                     \
        if (!(cond)) {                                                       \
            fprintf(stderr, "check failed (line %d): %s\n", __LINE__, #cond); \
            failures++;                                                      \
        }                                                                    \
    } while (0)

static int triple(int x) { return 3 * x; }

/* The callback of demo_each: adds into the double that ctx points to. */
static void accumulate(void *ctx, double v) { *(double *)ctx += v; }

int main(void) {
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 1;
    }

    /* Scalars. */
    printf("demo_add(40, 2) = %lld\n", (long long)demo_add(40, 2));
    printf("demo_mul(6, -7) = %d\n", demo_mul(6, -7));
    CHECK(demo_add(40, 2) == 42);
    CHECK(demo_mul(6, -7) == -42);

    /* A C array of double. */
    double xs[4] = {1.5, 2.5, 3.0, 4.0};
    printf("demo_sum = %.3f\n", demo_sum(xs, 4));
    demo_scale(xs, 4, 2.0);
    printf("scaled = %.3f %.3f %.3f %.3f\n", xs[0], xs[1], xs[2], xs[3]);
    CHECK(xs[3] == 8.0);

    /* A struct by pointer and by value. */
    struct Point p = {3.0, 4.0};
    printf("demo_point_norm = %.3f\n", demo_point_norm(&p));
    demo_point_scale(&p, 2.0);
    printf("point = (%.3f, %.3f)\n", p.x, p.y);
    struct Point q = {0.5, -1.0};
    struct Point r = demo_point_add(p, q);
    printf("demo_point_add = (%.3f, %.3f)\n", r.x, r.y);
    CHECK(sizeof(struct Point) == 16);
    CHECK(r.x == 6.5 && r.y == 7.0);

    /* Callbacks. */
    printf("demo_apply_twice(triple, 5) = %d\n", demo_apply_twice(triple, 5));
    double total = 0.0;
    demo_each(xs, 4, accumulate, &total);
    printf("demo_each total = %.3f\n", total);
    CHECK(demo_apply_twice(triple, 5) == 45);
    CHECK(total == 22.0);

    /* A C string in, the answer in the caller's buffer. */
    char buf[64];
    int n = demo_greet("Cirka", buf, sizeof buf);
    printf("demo_greet = %d \"%s\"\n", n, buf);
    char small[8];
    n = demo_greet("Cirka", small, sizeof small);
    printf("demo_greet (cap 8) = %d \"%s\"\n", n, small);
    CHECK(n == 7);

    int code = cirka_rt_shutdown();
    printf("cirka_rt_shutdown = %d\n", code);
    return code == CIRKA_RT_OK && failures == 0 ? 0 : 1;
}
