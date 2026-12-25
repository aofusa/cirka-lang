/* A small C library that main.cirka calls (FEAT-1041): 2D vectors passed
 * and returned by value, and a callback that gets a context pointer. */
#ifndef GEOM_H
#define GEOM_H

#include <stddef.h>

typedef struct Vec2 {
    double x, y;
} Vec2;

/* Called by geom_each for each point, with the context pointer that the
 * caller of geom_each gave. */
typedef void (*Visitor)(void *ctx, Vec2 p);

Vec2 vec2_add(Vec2 a, Vec2 b);
double vec2_dot(Vec2 a, Vec2 b);
Vec2 vec2_scale(Vec2 a, double k);

/* Calls visit(ctx, points[i]) for i = 0 .. n - 1. */
void geom_each(const Vec2 *points, size_t n, Visitor visit, void *ctx);

#endif
