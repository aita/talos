/* Fourth C VPI test module: object properties (vpiType, vpiSize, vpiVector,
 * vpiScalar, vpiSigned, vpiTopModule, vpiTimeUnit,
 * vpiTimePrecision, vpiDirection, vpiPortIndex) and vpi_put_value with
 * vpiBinStrVal / vpiOctStrVal / vpiHexStrVal / vpiDecStrVal / vpiScalarVal /
 * vpiIntVal / vpiRealVal. Run by tests/run_vpi.sh on tests/vpi/props.v;
 * compared with vvp running the same module (or tests/vpi/props.expect). */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>

static void show(const char *name) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    if (h == NULL) {
        vpi_printf("%s: not found\n", name);
        return;
    }
    vpi_printf("%s: %s size %d vector %d scalar %d signed %d\n", name, vpi_get_str(vpiType, h),
               (int)vpi_get(vpiSize, h), (int)vpi_get(vpiVector, h), (int)vpi_get(vpiScalar, h),
               (int)vpi_get(vpiSigned, h));
}

static PLI_INT32 props(PLI_BYTE8 *ud) {
    (void)ud;
    const char *names[] = {"top.r8", "top.r1", "top.rs", "top.n", "top.w4", "top.w1"};
    for (unsigned i = 0; i < sizeof names / sizeof names[0]; i++)
        show(names[i]);
    const char *params[] = {"top.P", "top.PV"};
    for (unsigned i = 0; i < 2; i++) {
        vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)params[i], NULL);
        vpi_printf("%s: %s size %d signed %d\n", params[i], vpi_get_str(vpiType, h), (int)vpi_get(vpiSize, h),
                   (int)vpi_get(vpiSigned, h));
    }
    vpiHandle top = vpi_handle_by_name("top", NULL);
    vpiHandle u = vpi_handle_by_name("top.u", NULL);
    vpi_printf("top: top %d unit %d precision %d\n", (int)vpi_get(vpiTopModule, top),
               (int)vpi_get(vpiTimeUnit, top), (int)vpi_get(vpiTimePrecision, top));
    vpi_printf("u: top %d def %s\n", (int)vpi_get(vpiTopModule, u), vpi_get_str(vpiDefName, u));
    vpiHandle it = vpi_iterate(vpiPort, u);
    vpiHandle p;
    static const char *dirs[] = {"none", "input", "output", "inout", "mixed", "noDirection"};
    while (it && (p = vpi_scan(it)) != NULL) {
        int d = (int)vpi_get(vpiDirection, p);
        vpi_printf("port %s index %d %s size %d\n", vpi_get_str(vpiName, p), (int)vpi_get(vpiPortIndex, p),
                   d >= 0 && d <= 5 ? dirs[d] : "?", (int)vpi_get(vpiSize, p));
    }
    return 0;
}

static void put_str(const char *name, int format, const char *s) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    s_vpi_value v;
    v.format = format;
    v.value.str = (PLI_BYTE8 *)s;
    vpi_put_value(h, &v, NULL, vpiNoDelay);
}

static PLI_INT32 put(PLI_BYTE8 *ud) {
    (void)ud;
    s_vpi_value v;
    put_str("top.r8", vpiBinStrVal, "1x0z");
    put_str("top.rs", vpiDecStrVal, "-17");
    put_str("top.n", vpiHexStrVal, "7f");
    v.format = vpiScalarVal;
    v.value.scalar = vpi1;
    vpi_put_value(vpi_handle_by_name("top.r1", NULL), &v, NULL, vpiNoDelay);
    v.format = vpiRealVal;
    v.value.real = 2.5;
    vpi_put_value(vpi_handle_by_name("top.f", NULL), &v, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 put2(PLI_BYTE8 *ud) {
    (void)ud;
    s_vpi_value v;
    put_str("top.r8", vpiOctStrVal, "377");
    put_str("top.rs", vpiDecStrVal, "100");
    v.format = vpiScalarVal;
    v.value.scalar = vpiZ;
    vpi_put_value(vpi_handle_by_name("top.r1", NULL), &v, NULL, vpiNoDelay);
    v.format = vpiIntVal;
    v.value.integer = -3;
    vpi_put_value(vpi_handle_by_name("top.n", NULL), &v, NULL, vpiNoDelay);
    return 0;
}

static void reg(const char *name, PLI_INT32 (*f)(PLI_BYTE8 *)) {
    s_vpi_systf_data d;
    memset(&d, 0, sizeof d);
    d.type = vpiSysTask;
    d.tfname = (PLI_BYTE8 *)name;
    d.calltf = f;
    vpi_register_systf(&d);
}

static void boot(void) {
    reg("$vpi_props", props);
    reg("$vpi_put", put);
    reg("$vpi_put2", put2);
}

void (*vlog_startup_routines[])(void) = {boot, 0};
