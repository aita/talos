// generic qsort (function-pointer comparator, byte-wise swaps) on ints, structs and strings
#include "lib.h"

typedef int (*cmp_fn)(const void *, const void *);

static void swap_bytes(char *a, char *b, size_t size) {
  while (size--) { char t = *a; *a++ = *b; *b++ = t; }
}
static void my_qsort(void *base, size_t n, size_t size, cmp_fn cmp) {
  char *b = base;
  while (n > 1) {
    if (n < 8) {                                  // insertion sort for small parts
      for (size_t i = 1; i < n; i++)
        for (size_t j = i; j > 0 && cmp(b + (j - 1) * size, b + j * size) > 0; j--)
          swap_bytes(b + (j - 1) * size, b + j * size, size);
      return;
    }
    swap_bytes(b, b + (n / 2) * size, size);      // middle element as pivot
    size_t last = 0;
    for (size_t i = 1; i < n; i++)
      if (cmp(b + i * size, b) < 0) { last++; swap_bytes(b + last * size, b + i * size, size); }
    swap_bytes(b, b + last * size, size);
    // recurse into the smaller half, loop on the larger one
    if (last < n - last - 1) { my_qsort(b, last, size, cmp); b += (last + 1) * size; n -= last + 1; }
    else { my_qsort(b + (last + 1) * size, n - last - 1, size, cmp); n = last; }
  }
}

static int cmp_int(const void *a, const void *b) {
  int x = *(const int *)a, y = *(const int *)b;
  return (x > y) - (x < y);
}
struct rec { short key; unsigned char tag; int value; };
static int cmp_rec(const void *a, const void *b) {
  const struct rec *x = a, *y = b;
  if (x->key != y->key) return x->key - y->key;
  return x->value - y->value;
}
static int cmp_str(const void *a, const void *b) { return strcmp(*(const char *const *)a, *(const char *const *)b); }

#define N 1500
static int nums[N];
static struct rec recs[300];
static const char *words[] = {"pipeline", "hazard", "forward", "stall", "branch", "delay", "slot", "fetch",
                              "decode", "execute", "memory", "writeback", "cache", "register", "alu", "mips"};
static uint32_t seed = 2463534242u;
static uint32_t rnd(void) { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; return seed; }

int main(void) {
  for (int i = 0; i < N; i++) nums[i] = (int)(rnd() % 200001u) - 100000;
  my_qsort(nums, N, sizeof nums[0], cmp_int);
  int ok = 1; uint32_t chk = 0;
  for (int i = 0; i < N; i++) { if (i && nums[i - 1] > nums[i]) ok = 0; chk = chk * 33u + (uint32_t)nums[i]; }
  print_str("ints sorted="); print_int(ok); print_str(" min="); print_int(nums[0]);
  print_str(" max="); print_int(nums[N - 1]); print_str(" chk=0x"); print_hex(chk); putchar('\n');

  for (int i = 0; i < 300; i++) { recs[i].key = (short)((int)(rnd() % 41u) - 20); recs[i].tag = (unsigned char)i; recs[i].value = (int)(rnd() % 1000u); }
  my_qsort(recs, 300, sizeof recs[0], cmp_rec);
  ok = 1; chk = 0;
  for (int i = 0; i < 300; i++) { if (i && cmp_rec(&recs[i - 1], &recs[i]) > 0) ok = 0; chk = chk * 31u + (uint32_t)recs[i].tag; }
  print_str("recs sorted="); print_int(ok); print_str(" first="); print_int(recs[0].key); putchar('/'); print_int(recs[0].value);
  print_str(" chk=0x"); print_hex(chk); putchar('\n');

  my_qsort(words, sizeof words / sizeof words[0], sizeof words[0], cmp_str);
  for (unsigned i = 0; i < sizeof words / sizeof words[0]; i++) { print_str(words[i]); putchar(i + 1 < sizeof words / sizeof words[0] ? ' ' : '\n'); }
  return 0;
}
