/* DPI-C argument and result types (IEEE 1800-2017 Annex H) */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

char t_byte(char a, char *o, char *io) { *o = a + 1; *io = *io * 2; return a - 1; }
unsigned char t_ubyte(unsigned char a) { return a + 200; }
short t_short(short a, short *o, short *io) { *o = -a; *io += 1000; return a * 2; }
int t_int(int a, int *o, int *io) { *o = a ^ 0x5a5a5a5a; *io = *io - a; return a * 3; }
unsigned int t_uint(unsigned int a) { return a + 0x80000000u; }
long long t_long(long long a, long long *o, long long *io) { *o = a << 20; *io = ~*io; return a * -7; }
double t_real(double a, double *o, double *io) { *o = a * a; *io = *io + 0.25; return a / 4; }
float t_sreal(float a, float *o, float *io) { *o = a + 1.5f; *io = *io * 2.0f; return a * 0.5f; }
svBit t_bit(svBit a, svBit *o, svBit *io) { *o = !a; *io = !*io; return a; }
svLogic t_logic(svLogic a, svLogic *o, svLogic *io) {
  /* 0 -> 1 -> z -> x -> 0 */
  *o = (svLogic)((a + 1) & 3);
  *io = *io == sv_x ? sv_0 : sv_x;
  return a;
}
const char *t_string(const char *a, const char **o, const char **io) {
  static char buf[64], buf2[64];
  snprintf(buf, sizeof buf, "<%s>", a);
  snprintf(buf2, sizeof buf2, "%s+%s", *io, a);
  *o = buf;
  *io = buf2;
  return "result";
}
void *t_new(int n) { int *p = (int *)malloc(sizeof(int)); *p = n; return p; }
int t_deref(void *p, void **o) { *o = p; return p ? *(int *)p : -1; }
void t_free(void *p) { free(p); }

/* packed vectors: canonical 32-bit chunks */
void t_bitvec(const svBitVecVal *a, svBitVecVal *o, svBitVecVal *io) {
  /* a: bit [69:0]; o = a rotated by 32 bits (chunk swap), io += 1 */
  o[0] = a[1];
  o[1] = a[0];
  o[2] = a[2] & 0x3f;
  unsigned long long lo = ((unsigned long long)io[1] << 32 | io[0]) + 1;
  io[0] = (svBitVecVal)lo;
  io[1] = (svBitVecVal)(lo >> 32);
  if (lo == 0) io[2] = (io[2] + 1) & 0x3f;
}
svBitVecVal t_bitvec_ret(const svBitVecVal *a) { return a[0] * 2 + 1; }
void t_logicvec(const svLogicVecVal *a, svLogicVecVal *o, svLogicVecVal *io) {
  /* a: logic [39:0]; o = a with x/z flipped (x <-> z) and 0/1 inverted */
  for (int i = 0; i < 2; i++) {
    unsigned m = i == 1 ? 0xff : 0xffffffff;
    unsigned av = a[i].aval, bv = a[i].bval;
    o[i].aval = (~av & ~bv | ~av & bv) & m; /* known: invert; z(0,1) -> x(1,1); x(1,1) -> z(0,1) */
    o[i].aval = ((~av & ~bv) | (~av & bv)) & m;
    o[i].bval = bv & m;
  }
  io[0].aval ^= 0xf0;
  io[0].bval = 0x0f;
}
int t_integer(const svLogicVecVal *a, svLogicVecVal *o) {
  o->aval = a->aval + 1;
  o->bval = 0;
  return a->bval != 0;
}
void t_struct(const svBitVecVal *a, svBitVecVal *o) {
  /* struct packed { byte x; shortint y; bit [6:0] z; } : 31 bits */
  unsigned v = a[0];
  unsigned z = v & 0x7f, y = (v >> 7) & 0xffff, x = (v >> 23) & 0xff;
  o[0] = (z << 24) | (y << 8) | x;
}
int t_enum(int e) { return e == 2 ? 0 : e + 1; }
void t_void(void) { printf("C: void function\n"); fflush(stdout); }
#ifdef __cplusplus
}
#endif
