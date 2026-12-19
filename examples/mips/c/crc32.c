// checksums over byte buffers: CRC32 (bitwise and table-driven), Adler-32, FNV-1a
#include "lib.h"

static uint32_t table[256];
static uint8_t data[4096];

static uint32_t crc32_bitwise(const uint8_t *p, size_t n) {
  uint32_t c = 0xFFFFFFFFu;
  while (n--) {
    c ^= *p++;
    for (int k = 0; k < 8; k++) c = (c >> 1) ^ (0xEDB88320u & (0u - (c & 1)));
  }
  return ~c;
}
static void crc32_init(void) {
  for (uint32_t i = 0; i < 256; i++) {
    uint32_t c = i;
    for (int k = 0; k < 8; k++) c = c & 1 ? (c >> 1) ^ 0xEDB88320u : c >> 1;
    table[i] = c;
  }
}
static uint32_t crc32_table(const uint8_t *p, size_t n) {
  uint32_t c = 0xFFFFFFFFu;
  while (n--) c = table[(c ^ *p++) & 0xFF] ^ (c >> 8);
  return ~c;
}
static uint32_t adler32(const uint8_t *p, size_t n) {
  uint32_t a = 1, b = 0;
  while (n--) { a = (a + *p++) % 65521u; b = (b + a) % 65521u; }
  return (b << 16) | a;
}
static uint32_t fnv1a(const uint8_t *p, size_t n) {
  uint32_t h = 2166136261u;
  while (n--) { h ^= *p++; h *= 16777619u; }
  return h;
}
static void line(const char *name, uint32_t v) { print_str(name); print_str(" = 0x"); print_hex(v); putchar('\n'); }

int main(void) {
  const char *check = "123456789";
  crc32_init();
  line("crc32(\"123456789\")", crc32_table((const uint8_t *)check, strlen(check)));   // cbf43926
  uint32_t s = 1;
  for (int i = 0; i < (int)sizeof data; i++) { s = s * 1103515245u + 12345u; data[i] = (uint8_t)(s >> 16); }
  uint32_t a = crc32_bitwise(data, sizeof data), b = crc32_table(data, sizeof data);
  line("crc32 bitwise", a);
  line("crc32 table  ", b);
  puts(a == b ? "crc32 match" : "crc32 MISMATCH");
  line("adler32", adler32(data, sizeof data));
  line("fnv1a  ", fnv1a(data, sizeof data));
  // odd lengths and unaligned starts exercise the byte paths
  uint32_t acc = 0;
  for (int off = 0; off < 4; off++) acc = acc * 31u + crc32_table(data + off, 1000 + off);
  line("unaligned mix", acc);
  return 0;
}
