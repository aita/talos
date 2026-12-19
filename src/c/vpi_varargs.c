/* Variadic entry points of the VPI API (Rust cannot define C variadic
 * functions on stable): format the message and hand it to Rust. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

extern int talos_vpi_write(unsigned int mcd, const char *s, int len);
extern int talos_vpi_control(int op, int arg);

static int emit(unsigned int mcd, const char *fmt, va_list ap) {
    char buf[1024];
    va_list ap2;
    va_copy(ap2, ap);
    int n = vsnprintf(buf, sizeof buf, fmt, ap);
    if (n < 0) {
        va_end(ap2);
        return n;
    }
    if ((size_t)n < sizeof buf) {
        va_end(ap2);
        return talos_vpi_write(mcd, buf, n);
    }
    char *big = malloc((size_t)n + 1);
    if (!big) {
        va_end(ap2);
        return -1;
    }
    vsnprintf(big, (size_t)n + 1, fmt, ap2);
    va_end(ap2);
    int r = talos_vpi_write(mcd, big, n);
    free(big);
    return r;
}

int vpi_vprintf(const char *fmt, va_list ap) { return emit(1, fmt, ap); }

int vpi_printf(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int r = emit(1, fmt, ap);
    va_end(ap);
    return r;
}

int vpi_mcd_vprintf(unsigned int mcd, const char *fmt, va_list ap) { return emit(mcd, fmt, ap); }

int vpi_mcd_printf(unsigned int mcd, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int r = emit(mcd, fmt, ap);
    va_end(ap);
    return r;
}

/* vpi_control(operation, ...): vpiStop / vpiFinish take a diagnostic level */
int vpi_control(int op, ...) {
    va_list ap;
    va_start(ap, op);
    int arg = va_arg(ap, int);
    va_end(ap);
    return talos_vpi_control(op, arg);
}

int vpi_sim_control(int op, ...) {
    va_list ap;
    va_start(ap, op);
    int arg = va_arg(ap, int);
    va_end(ap);
    return talos_vpi_control(op, arg);
}
