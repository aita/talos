#ifdef HOST
#include <unistd.h>
#endif
#include "lib.h"

#ifdef HOST
int putchar(int c) { char ch = (char)c; write(1, &ch, 1); return c & 0xFF; }
#else
// MMIO: 0xFFFF0010 UART TX data, 0xFFFF0014 UART status (bit0 = busy). In simulation the UART
// write is also echoed to stdout by tb.sv, so the same code prints in sim and on the board.
#define MMIO ((volatile unsigned *)0xFFFF0000u)
int putchar(int c) {
  while (MMIO[5] & 1) ;
  MMIO[4] = (unsigned)c & 0xFF;
  return c & 0xFF;
}
#endif

void print_str(const char *s) { while (*s) putchar(*s++); }
int puts(const char *s) { print_str(s); putchar('\n'); return 0; }

void print_uint(unsigned v) {
  char buf[12]; int n = 0;
  do { buf[n++] = (char)('0' + v % 10); v /= 10; } while (v);
  while (n) putchar(buf[--n]);
}
void print_int(int v) {
  if (v < 0) { putchar('-'); print_uint(0u - (unsigned)v); }
  else print_uint((unsigned)v);
}
void print_hex(unsigned v) {
  for (int i = 28; i >= 0; i -= 4) putchar("0123456789abcdef"[(v >> i) & 15]);
}

void *memcpy(void *dst, const void *src, size_t n) {
  unsigned char *d = dst; const unsigned char *s = src;
  if ((((unsigned long)d | (unsigned long)s) & 3) == 0) {
    while (n >= 4) { *(uint32_t *)d = *(const uint32_t *)s; d += 4; s += 4; n -= 4; }
  }
  while (n--) *d++ = *s++;
  return dst;
}
void *memset(void *dst, int c, size_t n) {
  unsigned char *d = dst;
  while (n && ((unsigned long)d & 3)) { *d++ = (unsigned char)c; n--; }
  uint32_t w = (unsigned char)c * 0x01010101u;
  while (n >= 4) { *(uint32_t *)d = w; d += 4; n -= 4; }
  while (n--) *d++ = (unsigned char)c;
  return dst;
}
int memcmp(const void *a, const void *b, size_t n) {
  const unsigned char *p = a, *q = b;
  for (; n; n--, p++, q++) if (*p != *q) return *p - *q;
  return 0;
}
size_t strlen(const char *s) { const char *p = s; while (*p) p++; return (size_t)(p - s); }
int strcmp(const char *a, const char *b) {
  while (*a && *a == *b) { a++; b++; }
  return (unsigned char)*a - (unsigned char)*b;
}
