/* C side of c_helper_needs_link_lib.cirka (BUG-0290): it calls a function of
 * OpenBLAS, which the program links too. The test harness names the library
 * in the helper's own link flags (`-lopenblas`, from the program's
 * `requires: lib:openblas`), because the interpreter opens every library
 * local: without its own dependency, the helper would not load. */
double cblas_ddot(const int n, const double *x, const int incx, const double *y,
                  const int incy);

double bug0290_dot3(void) {
  const double x[3] = {1, 2, 3};
  const double y[3] = {4, 5, 6};
  return cblas_ddot(3, x, 1, y, 1);
}
