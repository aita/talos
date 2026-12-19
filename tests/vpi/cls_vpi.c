/* C VPI test module for tests/vpi/cls.sv: class variables (vpiClassVar),
 * class objects (vpiClassObj), their properties and definitions, and a
 * string variable longer than 2048 characters. Compared
 * with tests/vpi/cls.expect (Icarus has no class objects in VPI). */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>
#include <sv_vpi_user.h>
#ifndef vpiClassObj
#define vpiClassObj 621
#endif

#define vpiClassDefn_ 652

static const char *tname(int t) {
    switch (t) {
    case vpiClassVar: return "vpiClassVar";
    case vpiClassObj: return "vpiClassObj";
    case vpiClassDefn_: return "vpiClassDefn";
    case vpiReg: return "vpiReg";
    case vpiRealVar: return "vpiRealVar";
    case vpiStringVar: return "vpiStringVar";
    case vpiIntVar: return "vpiIntVar";
    case vpiRegArray: return "vpiArrayVar";
    default: return "other";
    }
}

static void show_obj(const char *label, vpiHandle obj) {
    vpiHandle defn, it, p;
    s_vpi_value v;
    printf("%s: type %s", label, tname(vpi_get(vpiType, obj)));
    defn = vpi_handle(vpiClassDefn_, obj);
    printf(" class %s (%s)\n", defn ? vpi_get_str(vpiName, defn) : "?", defn ? tname(vpi_get(vpiType, defn)) : "-");
    it = vpi_iterate(vpiVariables, obj);
    while (it && (p = vpi_scan(it))) {
        int t = vpi_get(vpiType, p);
        printf("  %s %s size %d:", tname(t), vpi_get_str(vpiName, p), vpi_get(vpiSize, p));
        if (t == vpiClassVar) {
            vpiHandle o = vpi_handle(vpiClassObj, p);
            printf(" %s\n", o ? "object" : "null");
        } else if (t == vpiRegArray) {
            printf(" array\n");
        } else {
            v.format = t == vpiStringVar ? vpiStringVal : t == vpiRealVar ? vpiRealVal : vpiHexStrVal;
            vpi_get_value(p, &v);
            if (t == vpiRealVar) printf(" %g\n", v.value.real);
            else printf(" %s\n", v.value.str);
        }
    }
}

static PLI_INT32 cls_show(PLI_BYTE8 *ud) {
    vpiHandle sc = vpi_handle_by_name("top", NULL), it, p, head, o;
    (void)ud;
    it = vpi_iterate(vpiVariables, sc);
    while (it && (p = vpi_scan(it))) printf("top variable %s: %s\n", vpi_get_str(vpiName, p), tname(vpi_get(vpiType, p)));
    head = vpi_handle_by_name("top.head", NULL);
    o = vpi_handle(vpiClassObj, head);
    show_obj("head", o);
    {
        vpiHandle it2 = vpi_iterate(vpiVariables, o), q;
        while (it2 && (q = vpi_scan(it2)))
            if (vpi_get(vpiType, q) == vpiClassVar) show_obj("head.next", vpi_handle(vpiClassObj, q));
    }
    printf("none: %s\n", vpi_handle(vpiClassObj, vpi_handle_by_name("top.none", NULL)) ? "object" : "null");
    printf("plain: %s\n", vpi_handle(vpiClassObj, vpi_handle_by_name("top.plain", NULL)) ? "object" : "null");
    return 0;
}

static void put_int(vpiHandle obj, const char *prop, int x) {
    vpiHandle it = vpi_iterate(vpiVariables, obj), p;
    while (it && (p = vpi_scan(it))) {
        if (!strcmp(vpi_get_str(vpiName, p), prop)) {
            s_vpi_value v;
            v.format = vpiIntVal;
            v.value.integer = x;
            vpi_put_value(p, &v, NULL, vpiNoDelay);
            vpi_free_object(it);
            return;
        }
    }
}

static void put_str(vpiHandle obj, const char *prop, const char *x) {
    vpiHandle it = vpi_iterate(vpiVariables, obj), p;
    while (it && (p = vpi_scan(it))) {
        if (!strcmp(vpi_get_str(vpiName, p), prop)) {
            s_vpi_value v;
            v.format = vpiStringVal;
            v.value.str = (PLI_BYTE8 *)x;
            vpi_put_value(p, &v, NULL, vpiNoDelay);
            vpi_free_object(it);
            return;
        }
    }
}

static PLI_INT32 cls_poke(PLI_BYTE8 *ud) {
    vpiHandle o = vpi_handle(vpiClassObj, vpi_handle_by_name("top.head", NULL));
    vpiHandle it = vpi_iterate(vpiVariables, o), p, n = NULL;
    (void)ud;
    put_int(o, "id", 99);
    put_str(o, "tag", "poked");
    while (it && (p = vpi_scan(it))) if (vpi_get(vpiType, p) == vpiClassVar) n = vpi_handle(vpiClassObj, p);
    {
        s_vpi_value v;
        vpiHandle i2 = vpi_iterate(vpiVariables, n), q;
        while (i2 && (q = vpi_scan(i2)))
            if (!strcmp(vpi_get_str(vpiName, q), "data")) {
                v.format = vpiHexStrVal;
                v.value.str = "ee";
                vpi_put_value(q, &v, NULL, vpiNoDelay);
                vpi_free_object(i2);
                break;
            }
    }
    return 0;
}

/* strings of any length: read top.long_s, write a 100000-character string */
static PLI_INT32 cls_long(PLI_BYTE8 *ud) {
    static char buf[100001];
    vpiHandle h = vpi_handle_by_name("top.long_s", NULL);
    s_vpi_value v;
    size_t n;
    (void)ud;
    v.format = vpiStringVal;
    vpi_get_value(h, &v);
    n = strlen(v.value.str);
    printf("long_s: size %d len %d tail %s\n", vpi_get(vpiSize, h), (int)n, v.value.str + n - 3);
    memset(buf, 'v', 100000);
    buf[99999] = '!';
    buf[100000] = 0;
    v.format = vpiStringVal;
    v.value.str = buf;
    vpi_put_value(h, &v, NULL, vpiNoDelay);
    return 0;
}

static void reg(void) {
    static struct { const char *n; PLI_INT32 (*f)(PLI_BYTE8 *); } t[] = {{"$cls_show", cls_show}, {"$cls_poke", cls_poke}, {"$cls_long", cls_long}};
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
