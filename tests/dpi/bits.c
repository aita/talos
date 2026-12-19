/* svdpi.h bit and part selects on canonical packed vectors */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

static const char lc[4] = {'0', '1', 'z', 'x'};

void b_bits(const svBitVecVal *a, svBitVecVal *o) {
  /* a, o: bit [79:0] */
  printf("C: bits 0 %d 4 %d 31 %d 32 %d 79 %d\n", svGetBitselBit(a, 0), svGetBitselBit(a, 4), svGetBitselBit(a, 31), svGetBitselBit(a, 32),
         svGetBitselBit(a, 79));
  for (int i = 0; i < 80; i++) svPutBitselBit(o, i, svGetBitselBit(a, 79 - i));
  svBitVecVal p[2];
  svGetPartselBit(p, a, 28, 40);
  printf("C: part [67:28] %08x %02x\n", p[0], p[1] & 0xff);
  svGetPartselBit(p, a, 4, 8);
  printf("C: part [11:4] %02x\n", p[0]);
  svPutPartselBit(o, 0xabc, 30, 12);
  fflush(stdout);
}

void b_logic(const svLogicVecVal *a, svLogicVecVal *o) {
  /* a, o: logic [39:0] */
  printf("C: logic bits");
  for (int i = 39; i >= 32; i--) printf(" %c", lc[svGetBitselLogic(a, i)]);
  printf("\n");
  for (int i = 0; i < 40; i++) svPutBitselLogic(o, i, svGetBitselLogic(a, 39 - i));
  svLogicVecVal p[1];
  svGetPartselLogic(p, a, 30, 8);
  printf("C: part [37:30] aval %02x bval %02x\n", p[0].aval, p[0].bval);
  svLogicVecVal s;
  s.aval = 0x5;
  s.bval = 0x3;
  svPutPartselLogic(o, s, 0, 4);
  fflush(stdout);
}
#ifdef __cplusplus
}
#endif
