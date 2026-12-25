#include "geom.h"

Vec2 vec2_add(Vec2 a, Vec2 b) {
    Vec2 r = {a.x + b.x, a.y + b.y};
    return r;
}

double vec2_dot(Vec2 a, Vec2 b) { return a.x * b.x + a.y * b.y; }

Vec2 vec2_scale(Vec2 a, double k) {
    Vec2 r = {a.x * k, a.y * k};
    return r;
}

void geom_each(const Vec2 *points, size_t n, Visitor visit, void *ctx) {
    for (size_t i = 0; i < n; i++) {
        visit(ctx, points[i]);
    }
}
