// mul/div heavy: primes by trial division, gcd, signed div/mod corner cases, 16.16 fixed-point mandelbrot
#include "lib.h"

static int is_prime(unsigned n) {
  if (n < 2) return 0;
  for (unsigned d = 2; d * d <= n; d++) if (n % d == 0) return 0;
  return 1;
}
static unsigned gcd(unsigned a, unsigned b) { while (b) { unsigned t = a % b; a = b; b = t; } return a; }
static volatile int vdiv[] = {7, -7, 2147483647, -2147483647 - 1, 1000000, -3};

typedef int fix;                         // 16.16 fixed point
#define FIX(x) ((fix)((x) * 65536))
static fix fmul(fix a, fix b) { return (fix)(((long long)a * b) >> 16); }

int main(void) {
  unsigned count = 0, last = 0, sum = 0;
  for (unsigned n = 0; n < 6000; n++) if (is_prime(n)) { count++; last = n; sum += n; }
  print_str("primes<6000: "); print_uint(count); print_str(" last="); print_uint(last); print_str(" sum="); print_uint(sum); putchar('\n');

  unsigned g = 0;
  for (unsigned i = 1; i < 200; i++) g += gcd(i * 7919u, 1000003u * (i % 13 + 1));
  print_str("gcd sum="); print_uint(g); putchar('\n');

  for (int i = 0; i < 6; i++) {
    for (int j = 0; j < 6; j++) {
      int a = vdiv[i], b = vdiv[j];
      if (b == -1 && a == -2147483647 - 1) continue;
      print_int(a / b); putchar(' '); print_int(a % b); putchar(j == 5 ? '\n' : ' ');
    }
  }
  unsigned long long big = (unsigned long long)0xFFFFFFF1u * 0xFFFFFFF3u;
  print_hex((unsigned)(big >> 32)); print_hex((unsigned)big); putchar('\n');

  const char *shade = " .:-=+*#%@";
  for (int y = 0; y < 22; y++) {
    fix ci = FIX(-1.25) + y * (FIX(2.5) / 21);
    for (int x = 0; x < 64; x++) {
      fix cr = FIX(-2.2) + x * (FIX(3.0) / 63);
      fix zr = 0, zi = 0; int it = 0;
      while (it < 40) {
        fix zr2 = fmul(zr, zr), zi2 = fmul(zi, zi);
        if (zr2 + zi2 > FIX(4)) break;
        zi = 2 * fmul(zr, zi) + ci;
        zr = zr2 - zi2 + cr;
        it++;
      }
      putchar(shade[it * 9 / 40]);
    }
    putchar('\n');
  }
  return 0;
}
