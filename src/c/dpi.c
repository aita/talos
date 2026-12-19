/* The part of the DPI C API (svdpi.h, IEEE 1800-2017 Annex H) that needs no
 * simulator state: bit and part selects of canonical packed vectors and
 * access to open arrays. Open array handles point to a talos_oa built by
 * src/dpi.rs (keep the layouts in step). Functions that need the simulator
 * (scopes, user data) are in src/dpi.rs. */
#include <stdarg.h>
#include <stddef.h>
#include <string.h>
#include "svdpi.h"

#define OA_MAXD 8

typedef struct {
    char *data;
    int elem_size;
    /* packed dimension of an element */
    int pleft, pright;
    /* 0: integer / real / chandle / string elements, 1: bit, 2: logic */
    int kind;
    /* unpacked dimensions [ul[k]:ur[k]], the first one varies slowest;
       elements are stored in increasing index order in every dimension */
    int nd;
    int ul[OA_MAXD], ur[OA_MAXD];
} talos_oa;

int talos_dpi_c_anchor(void) { return 0; }

/* ------------------------------------------------------------ bit and part selects */

svBit svGetBitselBit(const svBitVecVal *s, int i) {
    return (s[i >> 5] >> (i & 31)) & 1;
}

svLogic svGetBitselLogic(const svLogicVecVal *s, int i) {
    const svLogicVecVal *w = &s[i >> 5];
    return ((w->aval >> (i & 31)) & 1) | (((w->bval >> (i & 31)) & 1) << 1);
}

void svPutBitselBit(svBitVecVal *d, int i, svBit s) {
    uint32_t m = 1u << (i & 31);
    d[i >> 5] = (d[i >> 5] & ~m) | ((s & 1) ? m : 0);
}

void svPutBitselLogic(svLogicVecVal *d, int i, svLogic s) {
    uint32_t m = 1u << (i & 31);
    svLogicVecVal *w = &d[i >> 5];
    w->aval = (w->aval & ~m) | ((s & 1) ? m : 0);
    w->bval = (w->bval & ~m) | ((s & 2) ? m : 0);
}

/* w bits of the word array s starting at bit i */
static uint32_t get_bits(const uint32_t *s, size_t stride, int i, int w) {
    uint64_t lo = s[(size_t)(i >> 5) * stride];
    uint64_t x = lo >> (i & 31);
    if ((i & 31) + w > 32)
        x |= (uint64_t)s[(size_t)((i >> 5) + 1) * stride] << (32 - (i & 31));
    return (uint32_t)(w >= 32 ? x : x & ((1u << w) - 1));
}

static void put_bits(uint32_t *d, size_t stride, int i, int w, uint32_t v) {
    for (int k = 0; k < w; k++) {
        int b = i + k;
        uint32_t m = 1u << (b & 31);
        uint32_t *p = &d[(size_t)(b >> 5) * stride];
        *p = (*p & ~m) | (((v >> k) & 1) ? m : 0);
    }
}

void svGetPartselBit(svBitVecVal *d, const svBitVecVal *s, int i, int w) {
    for (int k = 0; w > 0; k++, w -= 32, i += 32)
        d[k] = get_bits(s, 1, i, w > 32 ? 32 : w);
}

void svGetPartselLogic(svLogicVecVal *d, const svLogicVecVal *s, int i, int w) {
    for (int k = 0; w > 0; k++, w -= 32, i += 32) {
        int n = w > 32 ? 32 : w;
        d[k].aval = get_bits(&s->aval, 2, i, n);
        d[k].bval = get_bits(&s->bval, 2, i, n);
    }
}

void svPutPartselBit(svBitVecVal *d, const svBitVecVal s, int i, int w) {
    put_bits(d, 1, i, w > 32 ? 32 : w, s);
}

void svPutPartselLogic(svLogicVecVal *d, const svLogicVecVal s, int i, int w) {
    put_bits(&d->aval, 2, i, w > 32 ? 32 : w, s.aval);
    put_bits(&d->bval, 2, i, w > 32 ? 32 : w, s.bval);
}

/* ------------------------------------------------------------ open arrays */

#define OA(h) ((const talos_oa *)(h))

int svLeft(const svOpenArrayHandle h, int d) {
    return d == 0 ? OA(h)->pleft : d >= 1 && d <= OA(h)->nd ? OA(h)->ul[d - 1] : 0;
}

int svRight(const svOpenArrayHandle h, int d) {
    return d == 0 ? OA(h)->pright : d >= 1 && d <= OA(h)->nd ? OA(h)->ur[d - 1] : 0;
}

int svLow(const svOpenArrayHandle h, int d) {
    int l = svLeft(h, d), r = svRight(h, d);
    return l < r ? l : r;
}

int svHigh(const svOpenArrayHandle h, int d) {
    int l = svLeft(h, d), r = svRight(h, d);
    return l > r ? l : r;
}

int svIncrement(const svOpenArrayHandle h, int d) {
    return svLeft(h, d) >= svRight(h, d) ? 1 : -1;
}

int svSize(const svOpenArrayHandle h, int d) {
    return svHigh(h, d) - svLow(h, d) + 1;
}

int svDimensions(const svOpenArrayHandle h) {
    return OA(h)->nd;
}

void *svGetArrayPtr(const svOpenArrayHandle h) {
    return OA(h)->data;
}

int svSizeOfArray(const svOpenArrayHandle h) {
    int n = 1;
    for (int d = 1; d <= OA(h)->nd; d++)
        n *= svSize(h, d);
    return n * OA(h)->elem_size;
}

/* the element at unpacked indices ix[0..n), NULL when out of range or
   when n is not the number of unpacked dimensions (with none: the data) */
static char *elemv(const svOpenArrayHandle h, int n, const int *ix) {
    const talos_oa *a = OA(h);
    size_t off = 0;
    if (n != a->nd && !(a->nd == 0 && n == 1))
        return NULL;
    for (int d = 1; d <= a->nd; d++) {
        int k = ix[d - 1] - svLow(h, d);
        if (k < 0 || k >= svSize(h, d))
            return NULL;
        off = off * (size_t)svSize(h, d) + (size_t)k;
    }
    return a->data + off * (size_t)a->elem_size;
}

static char *elem(const svOpenArrayHandle h, int i) {
    return elemv(h, 1, &i);
}

static char *elem2(const svOpenArrayHandle h, int i, int j) {
    int ix[2] = {i, j};
    return elemv(h, 2, ix);
}

static char *elem3(const svOpenArrayHandle h, int i, int j, int k) {
    int ix[3] = {i, j, k};
    return elemv(h, 3, ix);
}

/* words of the packed element type */
static int pwords(const talos_oa *a) {
    int w = (a->pleft > a->pright ? a->pleft - a->pright : a->pright - a->pleft) + 1;
    return (w + 31) / 32;
}

/* an element in canonical 4-state form */
static void elem_get(const talos_oa *a, const char *e, uint32_t *av, uint32_t *bv, int n) {
    memset(av, 0, (size_t)n * 4);
    memset(bv, 0, (size_t)n * 4);
    if (a->kind == 2 && a->elem_size == 1) {
        av[0] = e[0] & 1;
        bv[0] = (e[0] >> 1) & 1;
    } else if (a->kind == 2) {
        const uint32_t *p = (const uint32_t *)e;
        for (int k = 0; k < n && 8 * k < a->elem_size; k++) {
            av[k] = p[2 * k];
            bv[k] = p[2 * k + 1];
        }
    } else if (a->kind == 1 && a->elem_size == 1) {
        av[0] = e[0] & 1;
    } else {
        size_t m = (size_t)a->elem_size < (size_t)n * 4 ? (size_t)a->elem_size : (size_t)n * 4;
        memcpy(av, e, m);
    }
}

static void elem_put(const talos_oa *a, char *e, const uint32_t *av, const uint32_t *bv, int n) {
    if (a->kind == 2 && a->elem_size == 1) {
        e[0] = (char)((av[0] & 1) | ((bv ? bv[0] & 1 : 0) << 1));
    } else if (a->kind == 2) {
        uint32_t *p = (uint32_t *)e;
        for (int k = 0; k < n && 8 * k < a->elem_size; k++) {
            p[2 * k] = av[k];
            p[2 * k + 1] = bv ? bv[k] : 0;
        }
    } else if (a->kind == 1 && a->elem_size == 1) {
        e[0] = (char)(av[0] & 1);
    } else {
        size_t m = (size_t)a->elem_size < (size_t)n * 4 ? (size_t)a->elem_size : (size_t)n * 4;
        memcpy(e, av, m);
    }
}

#define MAXW 64

static void get_vec(svBitVecVal *bd, svLogicVecVal *ld, const svOpenArrayHandle h, const char *e) {
    const talos_oa *a = OA(h);
    int n = pwords(a);
    uint32_t av[MAXW], bv[MAXW];
    if (!e || n > MAXW)
        return;
    elem_get(a, e, av, bv, n);
    for (int k = 0; k < n; k++) {
        if (bd)
            bd[k] = av[k];
        if (ld) {
            ld[k].aval = av[k];
            ld[k].bval = bv[k];
        }
    }
}

static void put_vec(const svOpenArrayHandle h, const svBitVecVal *bs, const svLogicVecVal *ls, char *e) {
    const talos_oa *a = OA(h);
    int n = pwords(a);
    uint32_t av[MAXW], bv[MAXW];
    if (!e || n > MAXW)
        return;
    for (int k = 0; k < n; k++) {
        av[k] = bs ? bs[k] : ls[k].aval;
        bv[k] = bs ? 0 : ls[k].bval;
    }
    elem_put(a, e, av, bv, n);
}

static svLogic get_scalar(const svOpenArrayHandle s, const char *e) {
    const talos_oa *a = OA(s);
    uint32_t av[MAXW], bv[MAXW];
    int n = pwords(a);
    if (!e || n > MAXW)
        return sv_x;
    elem_get(a, e, av, bv, n);
    return (svLogic)((av[0] & 1) | ((bv[0] & 1) << 1));
}

static void put_scalar(const svOpenArrayHandle d, svLogic v, char *e) {
    const talos_oa *a = OA(d);
    uint32_t av[MAXW], bv[MAXW];
    int n = pwords(a);
    if (!e || n > MAXW)
        return;
    elem_get(a, e, av, bv, n);
    av[0] = (av[0] & ~1u) | (v & 1);
    bv[0] = (bv[0] & ~1u) | ((v >> 1) & 1);
    elem_put(a, e, av, bv, n);
}

/* the element addressed by the variadic indices of the svGet... / svPut...
   functions without a dimension count: as many as the array has */
#define VA_ELEM(h, first, e)                       \
    char *e;                                       \
    {                                              \
        int ix_[OA_MAXD];                          \
        int nd_ = OA(h)->nd < 1 ? 1 : OA(h)->nd;   \
        va_list ap_;                               \
        ix_[0] = first;                            \
        va_start(ap_, first);                      \
        for (int k_ = 1; k_ < nd_ && k_ < OA_MAXD; k_++) \
            ix_[k_] = va_arg(ap_, int);            \
        va_end(ap_);                               \
        e = elemv(h, nd_, ix_);                    \
    }

void *svGetArrElemPtr(const svOpenArrayHandle h, int indx1, ...) {
    VA_ELEM(h, indx1, e)
    return e;
}
void *svGetArrElemPtr1(const svOpenArrayHandle h, int indx1) { return elem(h, indx1); }
void *svGetArrElemPtr2(const svOpenArrayHandle h, int indx1, int indx2) { return elem2(h, indx1, indx2); }
void *svGetArrElemPtr3(const svOpenArrayHandle h, int indx1, int indx2, int indx3) { return elem3(h, indx1, indx2, indx3); }

void svPutBitArrElemVecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    put_vec(d, s, NULL, e);
}
void svPutBitArrElem1VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1) { put_vec(d, s, NULL, elem(d, indx1)); }
void svPutBitArrElem2VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2) {
    put_vec(d, s, NULL, elem2(d, indx1, indx2));
}
void svPutBitArrElem3VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2, int indx3) {
    put_vec(d, s, NULL, elem3(d, indx1, indx2, indx3));
}

void svPutLogicArrElemVecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    put_vec(d, NULL, s, e);
}
void svPutLogicArrElem1VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1) { put_vec(d, NULL, s, elem(d, indx1)); }
void svPutLogicArrElem2VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2) {
    put_vec(d, NULL, s, elem2(d, indx1, indx2));
}
void svPutLogicArrElem3VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2, int indx3) {
    put_vec(d, NULL, s, elem3(d, indx1, indx2, indx3));
}

void svGetBitArrElemVecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    get_vec(d, NULL, s, e);
}
void svGetBitArrElem1VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1) { get_vec(d, NULL, s, elem(s, indx1)); }
void svGetBitArrElem2VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2) {
    get_vec(d, NULL, s, elem2(s, indx1, indx2));
}
void svGetBitArrElem3VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    get_vec(d, NULL, s, elem3(s, indx1, indx2, indx3));
}

void svGetLogicArrElemVecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    get_vec(NULL, d, s, e);
}
void svGetLogicArrElem1VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1) { get_vec(NULL, d, s, elem(s, indx1)); }
void svGetLogicArrElem2VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2) {
    get_vec(NULL, d, s, elem2(s, indx1, indx2));
}
void svGetLogicArrElem3VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    get_vec(NULL, d, s, elem3(s, indx1, indx2, indx3));
}

svBit svGetBitArrElem(const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    return get_scalar(s, e) & 1;
}
svBit svGetBitArrElem1(const svOpenArrayHandle s, int indx1) { return get_scalar(s, elem(s, indx1)) & 1; }
svBit svGetBitArrElem2(const svOpenArrayHandle s, int indx1, int indx2) { return get_scalar(s, elem2(s, indx1, indx2)) & 1; }
svBit svGetBitArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    return get_scalar(s, elem3(s, indx1, indx2, indx3)) & 1;
}

svLogic svGetLogicArrElem(const svOpenArrayHandle s, int indx1, ...) {
    VA_ELEM(s, indx1, e)
    return get_scalar(s, e);
}
svLogic svGetLogicArrElem1(const svOpenArrayHandle s, int indx1) { return get_scalar(s, elem(s, indx1)); }
svLogic svGetLogicArrElem2(const svOpenArrayHandle s, int indx1, int indx2) { return get_scalar(s, elem2(s, indx1, indx2)); }
svLogic svGetLogicArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    return get_scalar(s, elem3(s, indx1, indx2, indx3));
}

void svPutLogicArrElem(const svOpenArrayHandle d, svLogic value, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    put_scalar(d, value, e);
}
void svPutLogicArrElem1(const svOpenArrayHandle d, svLogic value, int indx1) { put_scalar(d, value, elem(d, indx1)); }
void svPutLogicArrElem2(const svOpenArrayHandle d, svLogic value, int indx1, int indx2) {
    put_scalar(d, value, elem2(d, indx1, indx2));
}
void svPutLogicArrElem3(const svOpenArrayHandle d, svLogic value, int indx1, int indx2, int indx3) {
    put_scalar(d, value, elem3(d, indx1, indx2, indx3));
}

void svPutBitArrElem(const svOpenArrayHandle d, svBit value, int indx1, ...) {
    VA_ELEM(d, indx1, e)
    put_scalar(d, value & 1, e);
}
void svPutBitArrElem1(const svOpenArrayHandle d, svBit value, int indx1) { put_scalar(d, value & 1, elem(d, indx1)); }
void svPutBitArrElem2(const svOpenArrayHandle d, svBit value, int indx1, int indx2) {
    put_scalar(d, value & 1, elem2(d, indx1, indx2));
}
void svPutBitArrElem3(const svOpenArrayHandle d, svBit value, int indx1, int indx2, int indx3) {
    put_scalar(d, value & 1, elem3(d, indx1, indx2, indx3));
}
