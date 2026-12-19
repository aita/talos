/* DPI calls with outputs from compiled processes (tests/dpi/jitout.sv) */
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif
void c_split(int a, int *hi, char *lo) { *hi = a >> 8; *lo = (char)(a & 255); }
int c_sum4(const int *a) { return a[0] + a[1] + a[2] + a[3]; }
int c_inc(int *x) { return ++*x; }
int c_scale(double r, double *o) { *o = r * 1.001; return r < 1e6; }
int c_step(int a, int *r) { *r = a * 2 + 1; return 0; }
void c_fill(svBitVecVal *v, int k) { v[0] = k & 255; v[1] = (k >> 3) & 255; v[2] = (k * 5) & 255; }
#ifdef __cplusplus
}
#endif
