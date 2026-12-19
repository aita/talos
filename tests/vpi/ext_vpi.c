/* C VPI test module for tests/vpi/ext.sv: value formats beyond Icarus
 * (short / long integers, raw vectors), vpi_get_value_array /
 * vpi_put_value_array, vpiStrengthVal writes, forced array elements (of
 * variables, and of nets together with force statements),
 * refused callbacks and vpiReset. Compared with tests/vpi/ext.expect. */
#include <stdio.h>
#include <string.h>
#include <stdint.h>
#include <vpi_user.h>

#ifndef vpiShortIntVal
#define vpiShortIntVal 14
#define vpiLongIntVal 15
#define vpiShortRealVal 16
#define vpiRawTwoStateVal 17
#define vpiRawFourStateVal 18
#endif
#define vpiUserAllocFlag_ 0x2000
typedef struct {
    PLI_UINT32 format;
    PLI_UINT32 flags;
    void *value;
} my_arrayvalue;
extern void vpi_get_value_array(vpiHandle, my_arrayvalue *, PLI_INT32 *, PLI_UINT32);
extern void vpi_put_value_array(vpiHandle, my_arrayvalue *, PLI_INT32 *, PLI_UINT32);

static vpiHandle H(const char *n) { return vpi_handle_by_name((PLI_BYTE8 *)n, NULL); }

static void dump(const char *tag, const unsigned char *b, int n) {
    printf("%s:", tag);
    for (int i = 0; i < n; i++) printf(" %02x", b[i]);
    printf("\n");
}

static PLI_INT32 ext_fmt(PLI_BYTE8 *ud) {
    s_vpi_value v;
    (void)ud;
    v.format = vpiShortIntVal;
    vpi_get_value(H("top.w16"), &v);
    printf("w16 as shortint: %d\n", v.value.integer);
    v.format = vpiLongIntVal;
    vpi_get_value(H("top.big"), &v);
    printf("big as longint: %lld\n", (long long)*(int64_t *)&v.value);
    v.format = vpiShortRealVal;
    vpi_get_value(H("top.rr"), &v);
    printf("rr as shortreal: %g\n", (double)*(float *)&v.value);
    v.format = vpiRawTwoStateVal;
    vpi_get_value(H("top.wide"), &v);
    dump("wide raw 2-state", (unsigned char *)v.value.misc, 9);
    v.format = vpiRawFourStateVal;
    vpi_get_value(H("top.fx"), &v);
    dump("fx raw 4-state (a, b)", (unsigned char *)v.value.misc, 2);
    /* puts */
    v.format = vpiShortIntVal;
    v.value.integer = -2;
    vpi_put_value(H("top.w16"), &v, NULL, vpiNoDelay);
    v.format = vpiLongIntVal;
    *(int64_t *)&v.value = 1234567890123LL;
    vpi_put_value(H("top.big"), &v, NULL, vpiNoDelay);
    {
        unsigned char raw[18] = {0xef, 0xbe, 0xad, 0xde, 0, 0, 0, 0, 0x3f};
        v.format = vpiRawTwoStateVal;
        v.value.misc = (PLI_BYTE8 *)raw;
        vpi_put_value(H("top.wide"), &v, NULL, vpiNoDelay);
    }
    {
        unsigned char raw[2] = {0x0a, 0x05}; /* a = 1010, b = 0101 */
        v.format = vpiRawFourStateVal;
        v.value.misc = (PLI_BYTE8 *)raw;
        vpi_put_value(H("top.fx"), &v, NULL, vpiNoDelay);
    }
    v.format = vpiShortRealVal;
    *(float *)&v.value = 0.5f;
    vpi_put_value(H("top.rr"), &v, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 ext_arrays(PLI_BYTE8 *ud) {
    my_arrayvalue a;
    PLI_INT32 idx = 1;
    int32_t ints[3];
    int16_t shorts[2] = {0x21, 0x22};
    unsigned char raw[3] = {0xa0, 0xa1, 0xa2};
    PLI_INT32 gi[2] = {1, 0};
    (void)ud;
    a.format = vpiIntVal;
    a.flags = 0;
    a.value = NULL;
    vpi_get_value_array(H("top.mem"), &a, &idx, 3);
    for (int i = 0; i < 3; i++) printf("mem int[%d] = %d\n", i, ((int32_t *)a.value)[i]);
    a.format = vpiShortIntVal;
    a.flags = vpiUserAllocFlag_;
    a.value = ints;
    vpi_get_value_array(H("top.mem"), &a, &idx, 2);
    printf("user allocated shortints: %d %d\n", ((int16_t *)ints)[0], ((int16_t *)ints)[1]);
    a.format = vpiShortIntVal;
    a.flags = 0;
    a.value = shorts;
    vpi_put_value_array(H("top.mem"), &a, &idx, 2);
    a.format = vpiRawTwoStateVal;
    a.value = raw;
    idx = 0;
    vpi_put_value_array(H("top.mem"), &a, &idx, 1);
    /* a two-dimensional array: from grid[1][0] on, row-major */
    a.format = vpiIntVal;
    a.flags = 0;
    a.value = NULL;
    vpi_get_value_array(H("top.grid"), &a, gi, 4);
    printf("grid from [1][0]: %d %d %d (%d)\n", ((int32_t *)a.value)[0], ((int32_t *)a.value)[1], ((int32_t *)a.value)[2], (int)(a.value != NULL));
    return 0;
}

static void put_strength(const char *name, int n, int logic, int s0, int s1) {
    s_vpi_strengthval st[8];
    s_vpi_value v;
    for (int i = 0; i < n; i++) { st[i].logic = logic; st[i].s0 = s0; st[i].s1 = s1; }
    v.format = vpiStrengthVal;
    v.value.strength = st;
    vpi_put_value(H(name), &v, NULL, vpiNoDelay);
}

static void show_strength(const char *name) {
    s_vpi_value v;
    vpiHandle h = H(name);
    int n = vpi_get(vpiSize, h);
    v.format = vpiStrengthVal;
    vpi_get_value(h, &v);
    printf("%s:", name);
    for (int i = n - 1; i >= 0; i--)
        printf(" %c(%02x,%02x)", "01zx"[v.value.strength[i].logic], v.value.strength[i].s0, v.value.strength[i].s1);
    printf("\n");
}

static PLI_INT32 ext_strength(PLI_BYTE8 *ud) {
    s_vpi_strengthval st[2];
    s_vpi_value v;
    (void)ud;
    /* a variable: the logic value is written, the strength is always strong */
    st[0].logic = vpi1; st[0].s0 = 0; st[0].s1 = vpiPullDrive;
    st[1].logic = vpi0; st[1].s0 = vpiWeakDrive; st[1].s1 = 0;
    v.format = vpiStrengthVal;
    v.value.strength = st;
    vpi_put_value(H("top.sv"), &v, NULL, vpiNoDelay);
    show_strength("top.sv");
    /* a net with strengths: both the value and the strengths are written */
    st[0].logic = vpi1; st[0].s0 = 0; st[0].s1 = vpiSupplyDrive;
    st[1].logic = vpiX; st[1].s0 = vpiWeakDrive; st[1].s1 = vpiPullDrive;
    vpi_put_value(H("top.t2"), &v, NULL, vpiNoDelay);
    show_strength("top.t2");
    put_strength("top.t2", 2, vpiZ, 0, 0);
    show_strength("top.t2");
    return 0;
}

static void force_elem(const char *name, const char *hex, int release) {
    s_vpi_value v;
    v.format = vpiHexStrVal;
    v.value.str = (PLI_BYTE8 *)hex;
    vpi_put_value(H(name), &v, NULL, release ? vpiReleaseFlag : vpiForceFlag);
}

static PLI_INT32 ext_force_elem(PLI_BYTE8 *ud) {
    (void)ud;
    force_elem("top.mem[1]", "ab", 0);
    force_elem("top.mem[3]", "cd", 0);
    return 0;
}

static PLI_INT32 ext_release_elem(PLI_BYTE8 *ud) {
    (void)ud;
    force_elem("top.mem[1]", "00", 1);
    force_elem("top.mem[3]", "00", 1);
    return 0;
}

/* elements of an array of nets, one also forced by a force statement */
static PLI_INT32 ext_force_net(PLI_BYTE8 *ud) {
    (void)ud;
    force_elem("top.nw[0]", "5a", 0);
    return 0;
}

/* a VPI release leaves the element forced by the force statement */
static PLI_INT32 ext_release_net(PLI_BYTE8 *ud) {
    (void)ud;
    force_elem("top.nw[0]", "00", 1);
    force_elem("top.nw[1]", "00", 1);
    return 0;
}

static PLI_INT32 dummy_cb(p_cb_data d) { (void)d; return 0; }

static PLI_INT32 ext_refuse(PLI_BYTE8 *ud) {
    s_cb_data cb;
    s_vpi_error_info e;
    (void)ud;
    memset(&cb, 0, sizeof cb);
    cb.cb_rtn = dummy_cb;
    cb.reason = cbStmt;
    cb.obj = H("top.cnt");
    printf("cbStmt handle: %s\n", vpi_register_cb(&cb) ? "accepted" : "refused");
    if (vpi_chk_error(&e)) printf("error level %d: %s\n", e.level, e.message);
    cb.reason = cbEndOfSimulation;
    printf("cbEndOfSimulation handle: %s\n", vpi_register_cb(&cb) ? "accepted" : "refused");
    vpi_control(vpiReset);
    if (vpi_chk_error(&e)) printf("vpiReset: error level %d: %s\n", e.level, e.message);
    return 0;
}

static void reg(void) {
    static struct { const char *n; PLI_INT32 (*f)(PLI_BYTE8 *); } t[] = {
        {"$ext_fmt", ext_fmt}, {"$ext_arrays", ext_arrays}, {"$ext_strength", ext_strength},
        {"$ext_force_elem", ext_force_elem}, {"$ext_release_elem", ext_release_elem}, {"$ext_refuse", ext_refuse},
        {"$ext_force_net", ext_force_net}, {"$ext_release_net", ext_release_net}};
    for (unsigned i = 0; i < sizeof t / sizeof t[0]; i++) {
        s_vpi_systf_data tf;
        memset(&tf, 0, sizeof tf);
        tf.type = vpiSysTask;
        tf.tfname = (PLI_BYTE8 *)t[i].n;
        tf.calltf = t[i].f;
        vpi_register_systf(&tf);
    }
}

void (*vlog_startup_routines[])(void) = {reg, 0};
