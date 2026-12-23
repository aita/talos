// Array method map (IEEE 1800-2023 7.12.5) and the name of the index method
// as the second iterator argument (7.12.4)
module t;
  int a[4] = '{3, 1, 4, 1};
  int d[];
  int q[$];
  string s[$];
  int m[string];
  real r[$];
  typedef enum {X, Y, Z} e_t;
  e_t e[$];
  int c[4];
  bit g[$];
  initial begin
    d = a.map(x) with (x * 2);
    $display("%p", d);
    q = d.map() with (item + item.index);
    $display("%p", q);
    s = a.map(x, i) with ($sformatf("%0d:%0d", x.i, x));
    $display("%p", s);
    r = q.map with (item / 2.0);
    $display("%p", r);
    e = a.map with (e_t'(item % 3));
    $display("%p %s", e, e[0].name());
    c = a.map with (item + 10);
    $display("%p", c);
    m["one"] = 1; m["two"] = 2;
    m = m.map(v) with (v * 100 + v.index.len());
    $display("%p", m);
    g = a.map(x) with (x > 1);
    $display("%p", g);
    q = {};
    q = q.map with (item + 1);
    $display("%0d", q.size());
    // index names
    q = a.find(x, i) with (x == 1 && x.i > 1);
    $display("%p", q);
    q = a.find_index(x, pos) with (x.pos == x);
    $display("%p", q);
    $display("%0d", a.sum(x, k) with (x * x.k));
    d = a;
    d.sort(x, k) with (x * 10 + x.k);
    $display("%p", d);
    // a method result as an operand
    foreach (q[i]) $display("q %0d", q[i]);
    $display("%0d", $size(a));
  end
endmodule
