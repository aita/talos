/* element accessors of multi-dimensional open arrays (see arrelem.sv) */
#include <stdio.h>
#include "svdpi.h"

#ifdef __cplusplus
extern "C" {
#endif

static char lc(svLogic l) { return "01zx"[l & 3]; }

/* invert every bit, read back through svGetBitArrElem2 */
void bits2(const svOpenArrayHandle a) {
    for (int i = svLow(a, 1); i <= svHigh(a, 1); i++)
        for (int j = svLow(a, 2); j <= svHigh(a, 2); j++)
            svPutBitArrElem2(a, !svGetBitArrElem2(a, i, j), i, j);
}

void bits3(const svOpenArrayHandle a) {
    printf("b3 dims %d [%d:%d][%d:%d][%d:%d]:", svDimensions(a), svLeft(a, 1), svRight(a, 1), svLeft(a, 2), svRight(a, 2), svLeft(a, 3), svRight(a, 3));
    for (int i = svLow(a, 1); i <= svHigh(a, 1); i++)
        for (int j = svLow(a, 2); j <= svHigh(a, 2); j++)
            for (int k = svLow(a, 3); k <= svHigh(a, 3); k++)
                printf(" %d", svGetBitArrElem3(a, i, j, k));
    printf("\n");
    svPutBitArrElem3(a, 1, 1, 1, 2);
    svPutBitArrElem3(a, 0, 2, 0, 3);
}

void vec2(const svOpenArrayHandle a) {
    svBitVecVal v;
    for (int i = svLow(a, 1); i <= svHigh(a, 1); i++)
        for (int j = svLow(a, 2); j <= svHigh(a, 2); j++) {
            svGetBitArrElem2VecVal(&v, a, i, j);
            v = (v + 0x10) & 0xfff;
            svPutBitArrElem2VecVal(a, &v, i, j);
        }
}

void vec3(const svOpenArrayHandle a) {
    svBitVecVal v;
    svGetBitArrElem3VecVal(&v, a, 1, 0, 1);
    printf("v3[1][0][1] = %x\n", v);
    v = 0xab;
    svPutBitArrElem3VecVal(a, &v, 0, 1, 0);
}

void logic1(const svOpenArrayHandle a) {
    printf("l1:");
    for (int i = 0; i < 4; i++) printf(" %c", lc(svGetLogicArrElem1(a, i)));
    printf("\n");
    svPutLogicArrElem1(a, sv_x, 0);
    svPutLogicArrElem1(a, sv_0, 2);
}

void logic2(const svOpenArrayHandle a) {
    printf("l2:");
    for (int i = 0; i < 2; i++)
        for (int j = 0; j < 2; j++) printf(" %c", lc(svGetLogicArrElem2(a, i, j)));
    printf("\n");
    svPutLogicArrElem2(a, sv_z, 0, 0);
    svPutLogicArrElem2(a, sv_1, 0, 1);
}

void logic3(const svOpenArrayHandle a) {
    printf("l3[1][0][1] = %c\n", lc(svGetLogicArrElem3(a, 1, 0, 1)));
    svPutLogicArrElem3(a, sv_1, 1, 1, 1);
    svPutLogicArrElem3(a, sv_z, 0, 0, 0);
}

void lvec2(const svOpenArrayHandle a) {
    svLogicVecVal v;
    svGetLogicArrElem2VecVal(&v, a, 0, 1);
    printf("lv2[0][1] aval %02x bval %02x\n", v.aval & 0x3f, v.bval & 0x3f);
    v.aval = 0x2a;
    v.bval = 0x01;
    svPutLogicArrElem2VecVal(a, &v, 1, 0);
}

void lvec3(const svOpenArrayHandle a) {
    svLogicVecVal v;
    svGetLogicArrElem3VecVal(&v, a, 0, 1, 0);
    printf("lv3[0][1][0] aval %x bval %x\n", v.aval & 0xf, v.bval & 0xf);
    v.aval = 0x5;
    v.bval = 0x0;
    svPutLogicArrElem3VecVal(a, &v, 1, 1, 1);
}

#ifdef __cplusplus
}
#endif
