// hello: strings from .rodata, an initialised global (.data), a .bss buffer, the tiny libc
#include "lib.h"

static const char msg[] = "Hello, world!";
int counter = 41;
char buf[32];

int main(void) {
  puts(msg);
  counter++;
  print_str("counter = "); print_int(counter); putchar('\n');
  memcpy(buf, msg, strlen(msg) + 1);
  buf[5] = ';';
  buf[12] = '?';
  puts(buf);
  print_str("strlen = "); print_int((int)strlen(buf)); putchar('\n');
  print_str("hex = 0x"); print_hex(0xDEADBEEFu); putchar('\n');
  print_str("min = "); print_int(-2147483647 - 1); putchar('\n');
  return 0;
}
