/* A C host that includes the header that `cirka build --emit-header`
 * wrote for tests/driver/exports/header.cirka (FEAT-0313) and calls an
 * export of each kind. Prints "ok" when every result is right. */
#include <stdio.h>
#include <string.h>

#include "api.h"

static int inc(int x) {
    return x + 1;
}

int main(void) {
    int ok = 1;
    if (cirka_rt_init() != CIRKA_RT_OK) {
        return 2;
    }
    /* Scalars. */
    ok &= mix(3, 4, 5) == 17;
    ok &= halve(3.0) == 1.5;
    /* A pointer to a struct, and a struct by value (in memory: 20 bytes). */
    struct Seg s = {{1, 2}, {3, 4}, {'a', 'b', 'c', 0}};
    ok &= seg_len(&s) == 10;
    struct Seg t = seg_swap(s);
    ok &= t.a.x == 3 && t.a.y == 4 && t.b.x == 1 && t.b.y == 2 && strcmp(t.tag, "abc") == 0;
    /* `void`. */
    struct Pt p = {7, 8};
    pt_reset(&p);
    ok &= p.x == 0 && p.y == 0;
    /* A union by value. */
    union Bits u;
    u.i = 42;
    ok &= bits_int(u) == 42;
    ok &= bits_echo(u).i == 42;
    /* A pointer to char, and a function pointer. */
    char word[] = "hi";
    ok &= first_char(word) == 'h';
    ok &= apply_twice(inc, 5) == 7;
    puts(ok ? "ok" : "wrong");
    if (cirka_rt_shutdown() != CIRKA_RT_OK) {
        return 3;
    }
    return ok ? 0 : 1;
}
