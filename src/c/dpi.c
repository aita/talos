/* The part of the DPI C API (svdpi.h, IEEE 1800-2017 Annex H) that needs no
 * simulator state: bit and part selects of canonical packed vectors and
 * access to open arrays. Open array handles point to a talos_oa built by
 * src/dpi.rs (keep the layouts in step). Functions that need the simulator
 * (scopes, user data) are in src/dpi.rs. */
#include <stdarg.h>
#include <stddef.h>
#include <string.h>
#include "svdpi.h"

typedef struct {
    char *data;
    int elem_size;
    int left, right;
    /* packed dimension of an element */
    int pleft, pright;
    /* 0: integer / real / chandle / string elements, 1: bit, 2: logic */
    int kind;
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
    return d == 0 ? OA(h)->pleft : d == 1 ? OA(h)->left : 0;
}

int svRight(const svOpenArrayHandle h, int d) {
    return d == 0 ? OA(h)->pright : d == 1 ? OA(h)->right : 0;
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
    (void)h;
    return 1;
}

void *svGetArrayPtr(const svOpenArrayHandle h) {
    return OA(h)->data;
}

int svSizeOfArray(const svOpenArrayHandle h) {
    return svSize(h, 1) * OA(h)->elem_size;
}

/* element at unpacked index i, NULL when out of range */
static char *elem(const svOpenArrayHandle h, int i) {
    const talos_oa *a = OA(h);
    /* elements are stored in increasing index order */
    int off = i - (a->left <= a->right ? a->left : a->right);
    if (off < 0 || off >= svSize(h, 1))
        return NULL;
    return a->data + (size_t)off * (size_t)a->elem_size;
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

static void get_vec(svBitVecVal *bd, svLogicVecVal *ld, const svOpenArrayHandle h, int i) {
    const talos_oa *a = OA(h);
    const char *e = elem(h, i);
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

static void put_vec(const svOpenArrayHandle h, const svBitVecVal *bs, const svLogicVecVal *ls, int i) {
    const talos_oa *a = OA(h);
    char *e = elem(h, i);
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

#define FIRST_INDEX(last, var)  \
    va_list ap;                 \
    va_start(ap, last);         \
    (void)ap;                   \
    va_end(ap);

void *svGetArrElemPtr(const svOpenArrayHandle h, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    return elem(h, indx1);
}
void *svGetArrElemPtr1(const svOpenArrayHandle h, int indx1) { return elem(h, indx1); }
void *svGetArrElemPtr2(const svOpenArrayHandle h, int indx1, int indx2) {
    (void)indx2;
    return elem(h, indx1);
}
void *svGetArrElemPtr3(const svOpenArrayHandle h, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    return elem(h, indx1);
}

void svPutBitArrElemVecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    put_vec(d, s, NULL, indx1);
}
void svPutBitArrElem1VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1) { put_vec(d, s, NULL, indx1); }
void svPutBitArrElem2VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2) {
    (void)indx2;
    put_vec(d, s, NULL, indx1);
}
void svPutBitArrElem3VecVal(const svOpenArrayHandle d, const svBitVecVal *s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    put_vec(d, s, NULL, indx1);
}

void svPutLogicArrElemVecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    put_vec(d, NULL, s, indx1);
}
void svPutLogicArrElem1VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1) { put_vec(d, NULL, s, indx1); }
void svPutLogicArrElem2VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2) {
    (void)indx2;
    put_vec(d, NULL, s, indx1);
}
void svPutLogicArrElem3VecVal(const svOpenArrayHandle d, const svLogicVecVal *s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    put_vec(d, NULL, s, indx1);
}

void svGetBitArrElemVecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    get_vec(d, NULL, s, indx1);
}
void svGetBitArrElem1VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1) { get_vec(d, NULL, s, indx1); }
void svGetBitArrElem2VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2) {
    (void)indx2;
    get_vec(d, NULL, s, indx1);
}
void svGetBitArrElem3VecVal(svBitVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    get_vec(d, NULL, s, indx1);
}

void svGetLogicArrElemVecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    get_vec(NULL, d, s, indx1);
}
void svGetLogicArrElem1VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1) { get_vec(NULL, d, s, indx1); }
void svGetLogicArrElem2VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2) {
    (void)indx2;
    get_vec(NULL, d, s, indx1);
}
void svGetLogicArrElem3VecVal(svLogicVecVal *d, const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    get_vec(NULL, d, s, indx1);
}

static svLogic get_scalar(const svOpenArrayHandle s, int i) {
    const talos_oa *a = OA(s);
    const char *e = elem(s, i);
    uint32_t av[MAXW], bv[MAXW];
    int n = pwords(a);
    if (!e || n > MAXW)
        return sv_x;
    elem_get(a, e, av, bv, n);
    return (svLogic)((av[0] & 1) | ((bv[0] & 1) << 1));
}

static void put_scalar(const svOpenArrayHandle d, svLogic v, int i) {
    const talos_oa *a = OA(d);
    char *e = elem(d, i);
    uint32_t av[MAXW], bv[MAXW];
    int n = pwords(a);
    if (!e || n > MAXW)
        return;
    elem_get(a, e, av, bv, n);
    av[0] = (av[0] & ~1u) | (v & 1);
    bv[0] = (bv[0] & ~1u) | ((v >> 1) & 1);
    elem_put(a, e, av, bv, n);
}

svBit svGetBitArrElem(const svOpenArrayHandle s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    return get_scalar(s, indx1) & 1;
}
svBit svGetBitArrElem1(const svOpenArrayHandle s, int indx1) { return get_scalar(s, indx1) & 1; }
svBit svGetBitArrElem2(const svOpenArrayHandle s, int indx1, int indx2) {
    (void)indx2;
    return get_scalar(s, indx1) & 1;
}
svBit svGetBitArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    return get_scalar(s, indx1) & 1;
}

svLogic svGetLogicArrElem(const svOpenArrayHandle s, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    return get_scalar(s, indx1);
}
svLogic svGetLogicArrElem1(const svOpenArrayHandle s, int indx1) { return get_scalar(s, indx1); }
svLogic svGetLogicArrElem2(const svOpenArrayHandle s, int indx1, int indx2) {
    (void)indx2;
    return get_scalar(s, indx1);
}
svLogic svGetLogicArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    return get_scalar(s, indx1);
}

void svPutLogicArrElem(const svOpenArrayHandle d, svLogic value, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    put_scalar(d, value, indx1);
}
void svPutLogicArrElem1(const svOpenArrayHandle d, svLogic value, int indx1) { put_scalar(d, value, indx1); }
void svPutLogicArrElem2(const svOpenArrayHandle d, svLogic value, int indx1, int indx2) {
    (void)indx2;
    put_scalar(d, value, indx1);
}
void svPutLogicArrElem3(const svOpenArrayHandle d, svLogic value, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    put_scalar(d, value, indx1);
}

void svPutBitArrElem(const svOpenArrayHandle d, svBit value, int indx1, ...) {
    FIRST_INDEX(indx1, ap)
    put_scalar(d, value & 1, indx1);
}
void svPutBitArrElem1(const svOpenArrayHandle d, svBit value, int indx1) { put_scalar(d, value & 1, indx1); }
void svPutBitArrElem2(const svOpenArrayHandle d, svBit value, int indx1, int indx2) {
    (void)indx2;
    put_scalar(d, value & 1, indx1);
}
void svPutBitArrElem3(const svOpenArrayHandle d, svBit value, int indx1, int indx2, int indx3) {
    (void)indx2;
    (void)indx3;
    put_scalar(d, value & 1, indx1);
}
