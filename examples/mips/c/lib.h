// tiny freestanding libc for the Talos MIPS example core (also builds on the host with -DHOST for cross-checking)
#pragma once
typedef __SIZE_TYPE__ size_t;
typedef unsigned int uint32_t;
typedef int int32_t;
typedef unsigned char uint8_t;
typedef unsigned short uint16_t;
typedef unsigned long long uint64_t;

int putchar(int c);
int puts(const char *s);          // appends '\n' like the standard one
void print_str(const char *s);    // no newline
void print_int(int v);            // decimal, no newline
void print_uint(unsigned v);
void print_hex(unsigned v);       // 8 hex digits, no newline
void *memcpy(void *dst, const void *src, size_t n);
void *memset(void *dst, int c, size_t n);
int memcmp(const void *a, const void *b, size_t n);
size_t strlen(const char *s);
int strcmp(const char *a, const char *b);
