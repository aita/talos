/*
 * svdpi.h - the C side of the SystemVerilog Direct Programming Interface
 * (IEEE 1800-2017 Annex H) as implemented by the talos simulator.
 *
 * Written for talos from the standard's function list; the functions are
 * exported by the talos executable and resolved when a library loaded with
 * `talos run -sv_lib NAME` (or `--sv-lib PATH`) is opened. Compile DPI code
 * with `cc -shared -fPIC -I<talos>/contrib/dpi ...`.
 */
#ifndef TALOS_SVDPI_H
#define TALOS_SVDPI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifndef DPI_DLLISPEC
#define DPI_DLLISPEC
#endif
#ifndef DPI_DLLESPEC
#define DPI_DLLESPEC
#endif
#ifndef DPI_EXTERN
#define DPI_EXTERN
#endif
#define XXTERN DPI_EXTERN DPI_DLLISPEC
#define EETERN DPI_EXTERN DPI_DLLESPEC

/* scalars: 0, 1, z, x */
typedef uint8_t svScalar;
typedef svScalar svBit;
typedef svScalar svLogic;
#ifndef sv_0
#define sv_0 0
#define sv_1 1
#define sv_z 2
#define sv_x 3
#endif

/* packed vectors: 32 bits per element, least significant element first;
 * 4-state elements are (aval, bval) pairs: 00 = 0, 10 = 1, 01 = z, 11 = x
 * (aval bit, bval bit) */
typedef uint32_t svBitVecVal;
#ifndef VPI_VECVAL
#define VPI_VECVAL
typedef struct t_vpi_vecval {
    uint32_t aval;
    uint32_t bval;
} s_vpi_vecval, *p_vpi_vecval;
#endif
typedef s_vpi_vecval svLogicVecVal;

/* number of 32-bit elements of a packed vector of WIDTH bits */
#define SV_PACKED_DATA_NELEMS(WIDTH) (((WIDTH) + 31) >> 5)
/* the N low bits set (1 <= N <= 32) */
#define SV_MASK(N) ((uint32_t)(~(~0ULL << (N))))
#define SV_GET_UNSIGNED_BITS(VALUE, N) ((N) == 32 ? (VALUE) : ((VALUE) & SV_MASK(N)))
#define SV_GET_SIGNED_BITS(VALUE, N) \
    ((N) == 32 ? (VALUE) : (((VALUE) & (1u << ((N) - 1))) ? ((VALUE) | ~SV_MASK(N)) : ((VALUE) & SV_MASK(N))))

typedef void *svScope;
typedef void *svOpenArrayHandle;

/* version of the DPI implemented */
XXTERN const char *svDpiVersion(void);

/* bit selects (i: bit index, 0 = least significant) */
XXTERN svBit svGetBitselBit(const svBitVecVal *s, int i);
XXTERN svLogic svGetBitselLogic(const svLogicVecVal *s, int i);
XXTERN void svPutBitselBit(svBitVecVal *d, int i, svBit s);
XXTERN void svPutBitselLogic(svLogicVecVal *d, int i, svLogic s);

/* part selects: d = s[i+w-1:i] / d[i+w-1:i] = s (1 <= w <= 32 for puts) */
XXTERN void svGetPartselBit(svBitVecVal *d, const svBitVecVal *s, int i, int w);
XXTERN void svGetPartselLogic(svLogicVecVal *d, const svLogicVecVal *s, int i, int w);
XXTERN void svPutPartselBit(svBitVecVal *d, const svBitVecVal s, int i, int w);
XXTERN void svPutPartselLogic(svLogicVecVal *d, const svLogicVecVal s, int i, int w);

/* open arrays: dimension 0 is the packed dimension, 1 the unpacked one */
XXTERN int svLeft(const svOpenArrayHandle h, int d);
XXTERN int svRight(const svOpenArrayHandle h, int d);
XXTERN int svLow(const svOpenArrayHandle h, int d);
XXTERN int svHigh(const svOpenArrayHandle h, int d);
XXTERN int svIncrement(const svOpenArrayHandle h, int d);
XXTERN int svSize(const svOpenArrayHandle h, int d);
XXTERN int svDimensions(const svOpenArrayHandle h);
XXTERN void *svGetArrayPtr(const svOpenArrayHandle h);
XXTERN int svSizeOfArray(const svOpenArrayHandle h);

XXTERN void *svGetArrElemPtr(const svOpenArrayHandle h, int indx1, ...);
XXTERN void *svGetArrElemPtr1(const svOpenArrayHandle h, int indx1);
XXTERN void *svGetArrElemPtr2(const svOpenArrayHandle h, int indx1, int indx2);
XXTERN void *svGetArrElemPtr3(const svOpenArrayHandle h, int indx1, int indx2, int indx3);

XXTERN void svPutBitArrElemVecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, ...);
XXTERN void svPutBitArrElem1VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1);
XXTERN void svPutBitArrElem2VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2);
XXTERN void svPutBitArrElem3VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2, int indx3);
XXTERN void svPutLogicArrElemVecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, ...);
XXTERN void svPutLogicArrElem1VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1);
XXTERN void svPutLogicArrElem2VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2);
XXTERN void svPutLogicArrElem3VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2, int indx3);

XXTERN void svGetBitArrElemVecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, ...);
XXTERN void svGetBitArrElem1VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1);
XXTERN void svGetBitArrElem2VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2);
XXTERN void svGetBitArrElem3VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3);
XXTERN void svGetLogicArrElemVecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, ...);
XXTERN void svGetLogicArrElem1VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1);
XXTERN void svGetLogicArrElem2VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2);
XXTERN void svGetLogicArrElem3VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3);

XXTERN svBit svGetBitArrElem(const svOpenArrayHandle s, int indx1, ...);
XXTERN svBit svGetBitArrElem1(const svOpenArrayHandle s, int indx1);
XXTERN svBit svGetBitArrElem2(const svOpenArrayHandle s, int indx1, int indx2);
XXTERN svBit svGetBitArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3);
XXTERN svLogic svGetLogicArrElem(const svOpenArrayHandle s, int indx1, ...);
XXTERN svLogic svGetLogicArrElem1(const svOpenArrayHandle s, int indx1);
XXTERN svLogic svGetLogicArrElem2(const svOpenArrayHandle s, int indx1, int indx2);
XXTERN svLogic svGetLogicArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3);
XXTERN void svPutLogicArrElem(const svOpenArrayHandle d, svLogic value, int indx1, ...);
XXTERN void svPutLogicArrElem1(const svOpenArrayHandle d, svLogic value, int indx1);
XXTERN void svPutLogicArrElem2(const svOpenArrayHandle d, svLogic value, int indx1, int indx2);
XXTERN void svPutLogicArrElem3(const svOpenArrayHandle d, svLogic value, int indx1, int indx2, int indx3);
XXTERN void svPutBitArrElem(const svOpenArrayHandle d, svBit value, int indx1, ...);
XXTERN void svPutBitArrElem1(const svOpenArrayHandle d, svBit value, int indx1);
XXTERN void svPutBitArrElem2(const svOpenArrayHandle d, svBit value, int indx1, int indx2);
XXTERN void svPutBitArrElem3(const svOpenArrayHandle d, svBit value, int indx1, int indx2, int indx3);

/* the context of context imports and of calls into SystemVerilog */
XXTERN svScope svGetScope(void);
XXTERN svScope svSetScope(const svScope scope);
XXTERN const char *svGetNameFromScope(const svScope);
XXTERN svScope svGetScopeFromName(const char *scopeName);
XXTERN int svPutUserData(const svScope scope, void *userKey, void *userData);
XXTERN void *svGetUserData(const svScope scope, void *userKey);
XXTERN int svGetCallerInfo(const char **fileName, int *lineNumber);

/* disable protocol of imported tasks (talos never disables a DPI call) */
XXTERN int svIsDisabledState(void);
XXTERN void svAckDisabledState(void);

#undef XXTERN
#undef EETERN

#ifdef __cplusplus
}
#endif

#endif
