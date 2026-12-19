// benchmark: integer matrix multiply + a coremark-like mix (linked list, state machine, crc16)
#include "lib.h"

#define N 24
static int A[N][N], B[N][N], C[N][N];

static void matmul(void) {
  for (int i = 0; i < N; i++)
    for (int j = 0; j < N; j++) {
      int s = 0;
      for (int k = 0; k < N; k++) s += A[i][k] * B[k][j];
      C[i][j] = s;
    }
}

struct node { struct node *next; int key, val; };
static struct node pool[200];

static struct node *list_reverse(struct node *p) {
  struct node *r = 0;
  while (p) { struct node *n = p->next; p->next = r; r = p; p = n; }
  return r;
}
static int list_find_sum(struct node *p, int mask) {
  int s = 0;
  for (; p; p = p->next) if ((p->key & mask) == 0) s += p->val;
  return s;
}

static uint16_t crc16(uint16_t crc, uint8_t b) {
  crc ^= b;
  for (int i = 0; i < 8; i++) crc = crc & 1 ? (crc >> 1) ^ 0xA001 : crc >> 1;
  return crc;
}

// classify characters of a string like coremark's core_state
static const char text[] = "5012,1.25e3,-874,+0.5e-2,7x7,123.45,abc,0xff,-.,3e,42";
static int state_machine(int counts[4]) {
  int st = 0, transitions = 0;
  for (const char *p = text; ; p++) {
    char c = *p;
    int ns;
    if (c == ',' || c == 0) { counts[st]++; ns = 0; }
    else if (c >= '0' && c <= '9') ns = st == 0 ? 1 : st;
    else if (c == '.' || c == 'e' || c == '+' || c == '-') ns = st == 3 ? 3 : 2;
    else ns = 3;
    if (ns != st) transitions++;
    st = ns;
    if (c == 0) break;
  }
  return transitions;
}

int main(void) {
  for (int i = 0; i < N; i++)
    for (int j = 0; j < N; j++) { A[i][j] = (i * 7 + j * 3) % 17 - 8; B[i][j] = (i * 5 + j * 11) % 13 - 6; }
  uint32_t mchk = 0;
  for (int r = 0; r < 12; r++) {
    matmul();
    for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) mchk = mchk * 17u + (uint32_t)C[i][j];
    A[r % N][r % N] += C[N - 1 - r % N][r % N] & 15;
  }
  print_str("matmul chk=0x"); print_hex(mchk); putchar('\n');

  uint32_t lchk = 0;
  for (int i = 0; i < 200; i++) { pool[i].next = i + 1 < 200 ? &pool[i + 1] : 0; pool[i].key = (i * 37) & 255; pool[i].val = i * i - 100; }
  struct node *head = &pool[0];
  for (int r = 0; r < 120; r++) {
    head = list_reverse(head);
    lchk += (uint32_t)list_find_sum(head, (r & 7) | 1) + (uint32_t)head->key;
  }
  print_str("list chk=0x"); print_hex(lchk); putchar('\n');

  int counts[4] = {0, 0, 0, 0}, tr = 0;
  for (int r = 0; r < 300; r++) tr += state_machine(counts);
  print_str("state tr="); print_int(tr); print_str(" counts="); for (int i = 0; i < 4; i++) { print_int(counts[i]); putchar(i < 3 ? ',' : '\n'); }

  uint16_t crc = 0;
  for (int r = 0; r < 40; r++) for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) crc = crc16(crc, (uint8_t)C[i][j]);
  print_str("crc16=0x"); print_hex(crc); putchar('\n');
  return 0;
}
