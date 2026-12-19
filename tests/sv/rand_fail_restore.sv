// A failed randomize() leaves the random variables, random dynamic arrays
// and queues included, unchanged (IEEE 1800-2017 18.6.3); constant
// subexpressions of constraints are folded with the usual operator
// semantics
class C;
  int n, s;
  rand int d[];
  rand bit [7:0] q[$];
  rand int x;
  constraint c {
    d.size() == n;
    foreach (d[i]) d[i] == i;
    d.sum() == s;
    q.size() == n;
    foreach (q[i]) q[i] == 8'(2 * i + 1);
    x == ((7 * 6) % 10 + (20 >> 2) - (3 - 5)) * 2 / 3 + (1 << 4) - (6 & 3) + (5 | 8) + (6 ^ 3);
  }
endclass
module t;
  initial begin
    C c = new;
    int ok;
    c.n = 3; c.s = 3;
    ok = c.randomize();
    $display("%0d %p %p %0d", ok, c.d, c.q, c.x);
    c.n = 4; c.s = 100;
    ok = c.randomize();
    $display("%0d %p %p %0d", ok, c.d, c.q, c.x);
    c = new;
    c.n = 2; c.s = 9;
    ok = c.randomize();
    $display("%0d %0d %0d", ok, c.d.size(), c.q.size());
  end
endmodule
