/* The variadic functions of the DPI C API (svdpi.h, IEEE 1800-2017
 * Annex H): the open-array element accessors without a dimension count,
 * which take as many indices as the array has unpacked dimensions. Stable
 * Rust cannot define C variadic functions, so these read their indices
 * here and call the Rust implementation (src/dpi_svdpi.rs), which also has
 * every other svdpi.h function that needs no simulator state. */
#include <stdarg.h>
#include "svdpi.h"

#define OA_MAXD 8

extern char *talos_dpi_elemv(const svOpenArrayHandle h, int n, const int *ix);
extern void talos_dpi_get_vec(svBitVecVal *bd, svLogicVecVal *ld, const svOpenArrayHandle h, const char *e);
extern void talos_dpi_put_vec(const svOpenArrayHandle h, const svBitVecVal *bs, const svLogicVecVal *ls, char *e);
extern svLogic talos_dpi_get_scalar(const svOpenArrayHandle h, const char *e);
extern void talos_dpi_put_scalar(const svOpenArrayHandle h, svLogic v, char *e);

int talos_dpi_c_anchor(void) { return 0; }

/* the element addressed by the variadic indices: as many as the array has
   unpacked dimensions (at least one) */
#define VA_ELEM(h, first, e)                                  \
    char *e;                                                  \
    {                                                         \
        int ix_[OA_MAXD];                                     \
        int nd_ = svDimensions(h) < 1 ? 1 : svDimensions(h);  \
        va_list ap_;                                          \
        ix_[0] = first;                                       \
        va_start(ap_, first);                                 \
        for (int k_ = 1; k_ < nd_ && k_ < OA_MAXD; k_++)      \
            ix_[k_] = va_arg(ap_, int);                       \
        va_end(ap_);                                          \
        e = talos_dpi_elemv(h, nd_, ix_);                     \
    }

void *svGetArrElemPtr(const svOpenArrayHandle h, int indx1, ...) {
    VA_ELEM(h, indx1, e)
    return e;
}

void svPutBitArrElemVecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    talos_dpi_put_vec(d, s, 0, e);
}

void svPutLogicArrElemVecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    talos_dpi_put_vec(d, 0, s, e);
}

void svGetBitArrElemVecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    talos_dpi_get_vec(d, 0, s, e);
}

void svGetLogicArrElemVecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    talos_dpi_get_vec(0, d, s, e);
}

svBit svGetBitArrElem(const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    return talos_dpi_get_scalar(s, e) & 1;
}

svLogic svGetLogicArrElem(const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    return talos_dpi_get_scalar(s, e);
}

void svPutLogicArrElem(const svOpenArrayHandle d, svLogic value, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    talos_dpi_put_scalar(d, value, e);
}

void svPutBitArrElem(const svOpenArrayHandle d, svBit value, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    talos_dpi_put_scalar(d, value & 1, e);
}
