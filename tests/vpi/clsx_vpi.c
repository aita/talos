/* C VPI test module for tests/vpi/clsx.sv: declared types of class
 * properties, array properties and their elements, methods and constraints
 * (IEEE 1800-2017 37.29, 37.31). Compared with tests/vpi/clsx.expect
 * (Icarus has no class objects in VPI). */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>
#include <sv_vpi_user.h>
#ifndef vpiClassObj
#define vpiClassObj 621
#endif
#ifndef vpiEnumVar
#define vpiEnumVar 617
#endif
#ifndef vpiStructVar
#define vpiStructVar 618
#endif
#define vpiClassDefn_ 652
#define vpiConstraint_ 653
#define vpiMethods_ 730
#define vpiArrayType_ 606
#define vpiRandType_ 610
#define vpiIsRandomized_ 608
#define vpiVirtual_ 635
#define vpiIsConstraintEnabled_ 638

static const char *tname(int t) {
    switch (t) {
    case vpiClassVar: return "vpiClassVar";
    case vpiReg: return "vpiLogicVar";
    case vpiRealVar: return "vpiRealVar";
    case vpiStringVar: return "vpiStringVar";
    case vpiIntVar: return "vpiIntVar";
    case vpiByteVar: return "vpiByteVar";
    case vpiShortIntVar: return "vpiShortIntVar";
    case vpiLongIntVar: return "vpiLongIntVar";
    case vpiBitVar: return "vpiBitVar";
    case vpiIntegerVar: return "vpiIntegerVar";
    case vpiTimeVar: return "vpiTimeVar";
    case vpiEnumVar: return "vpiEnumVar";
    case vpiStructVar: return "vpiStructVar";
    case vpiRegArray: return "vpiArrayVar";
    case vpiFunction: return "vpiFunction";
    case vpiTask: return "vpiTask";
    case vpiConstraint_: return "vpiConstraint";
    default: return "other";
    }
}

static void show_val(vpiHandle p) {
    s_vpi_value v;
    int t = vpi_get(vpiType, p);
    if (t == vpiClassVar) {
        printf(" %s", vpi_handle(vpiClassObj, p) ? "object" : "null");
        return;
    }
    v.format = t == vpiStringVar ? vpiStringVal : t == vpiRealVar ? vpiRealVal : vpiDecStrVal;
    vpi_get_value(p, &v);
    if (t == vpiRealVar) printf(" %g", v.value.real);
    else printf(" %s", v.value.str);
}

static void show_obj(vpiHandle o) {
    vpiHandle it = vpi_iterate(vpiVariables, o), p, e, ei;
    while (it && (p = vpi_scan(it))) {
        int t = vpi_get(vpiType, p);
        printf("  %s %s size %d signed %d", tname(t), vpi_get_str(vpiName, p), vpi_get(vpiSize, p), vpi_get(vpiSigned, p));
        if (vpi_get(vpiRandType_, p) != 1) printf(" rand %d randomized %d", vpi_get(vpiRandType_, p), vpi_get(vpiIsRandomized_, p));
        if (t != vpiRegArray) {
            printf(":");
            show_val(p);
            printf("\n");
            continue;
        }
        printf(" arraytype %d:", vpi_get(vpiArrayType_, p));
        ei = vpi_iterate(vpiReg, p);
        while (ei && (e = vpi_scan(ei))) {
            printf(" %s(%s)=", vpi_get_str(vpiName, e), tname(vpi_get(vpiType, e)));
            show_val(e);
            if (vpi_handle(vpiParent, e) == NULL) printf("!");
        }
        printf("\n");
    }
}

static vpiHandle prop(vpiHandle o, const char *name) {
    vpiHandle it = vpi_iterate(vpiVariables, o), p;
    while (it && (p = vpi_scan(it)))
        if (!strcmp(vpi_get_str(vpiName, p), name)) {
            vpi_free_object(it);
            return p;
        }
    return NULL;
}

static void put_int(vpiHandle h, int x) {
    s_vpi_value v;
    v.format = vpiIntVal;
    v.value.integer = x;
    vpi_put_value(h, &v, NULL, vpiNoDelay);
}

static void show_defn(vpiHandle defn, vpiHandle obj) {
    vpiHandle it, m;
    printf("class %s methods:", vpi_get_str(vpiName, defn));
    it = vpi_iterate(vpiMethods_, defn);
    while (it && (m = vpi_scan(it)))
        printf(" %s %s(virtual %d)", tname(vpi_get(vpiType, m)), vpi_get_str(vpiFullName, m), vpi_get(vpiVirtual_, m));
    printf("\n  constraints of the class:");
    it = vpi_iterate(vpiConstraint_, defn);
    while (it && (m = vpi_scan(it))) printf(" %s", vpi_get_str(vpiFullName, m));
    printf("\n  constraints of the object:");
    it = vpi_iterate(vpiConstraint_, obj);
    while (it && (m = vpi_scan(it))) printf(" %s(%s, enabled %d)", vpi_get_str(vpiName, m), tname(vpi_get(vpiType, m)), vpi_get(vpiIsConstraintEnabled_, m));
    printf("\n");
}

static PLI_INT32 clsx_show(PLI_BYTE8 *ud) {
    vpiHandle o = vpi_handle(vpiClassObj, vpi_handle_by_name("top.it", NULL));
    vpiHandle d = vpi_handle(vpiClassObj, vpi_handle_by_name("top.dv", NULL));
    vpiHandle p, e;
    (void)ud;
    printf("it:\n");
    show_obj(o);
    show_defn(vpi_handle(vpiClassDefn_, o), o);
    show_defn(vpi_handle(vpiClassDefn_, d), d);
    printf("dv.ri: rand %d randomized %d\n", vpi_get(vpiRandType_, prop(d, "ri")), vpi_get(vpiIsRandomized_, prop(d, "ri")));
    /* elements by index (declared index / position / key), and writes */
    p = prop(o, "fb");
    e = vpi_handle_by_index(p, 0);
    printf("fb[0] = %s", e ? vpi_get_str(vpiName, e) : "null");
    show_val(e);
    printf("; fb[3]: %s\n", vpi_handle_by_index(p, 3) ? "found" : "null");
    put_int(e, -9);
    put_int(vpi_handle_by_index(prop(o, "fa"), 2), 31);
    put_int(vpi_handle_by_index(prop(o, "da"), 1), 81);
    put_int(vpi_handle_by_index(prop(o, "q"), 0), 41);
    put_int(vpi_handle_by_index(prop(o, "aa"), 3), 34);
    printf("aa[5]: %s\n", vpi_handle_by_index(prop(o, "aa"), 5) ? "found" : "null");
    {
        s_vpi_value v;
        v.format = vpiStringVal;
        v.value.str = "new";
        vpi_put_value(vpi_handle_by_index(prop(o, "sq"), 1), &v, NULL, vpiNoDelay);
    }
    e = vpi_handle_by_index(prop(o, "kids"), 0);
    printf("kids[0]: %s class %s\n", tname(vpi_get(vpiType, e)), vpi_get_str(vpiName, vpi_handle(vpiClassDefn_, vpi_handle(vpiClassObj, e))));
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf;
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.tfname = "$clsx_show";
    tf.calltf = clsx_show;
    vpi_register_systf(&tf);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
