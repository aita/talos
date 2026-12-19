// == and != with an assignment pattern operand take its type from the other
// operand (IEEE 1800-2017 11.4.5, 10.9); struct members of class handle type
module top;
  real rq[$][2];
  int iq[$][3];
  typedef struct { int a; real r; } pr_t;
  pr_t ps[$];
  pr_t p;
  int q[$];
  int fa[2];
  class V; int v; int w[$]; endclass
  typedef struct { V c; int k; } sc_t;
  sc_t s, sa[2];
  initial begin
    rq.push_back('{1.0, 2.0});
    rq.push_back('{1.5, -0.0});
    $display("%0d %0d %0d", rq[0] == '{1.0, 2.0}, rq[1] == '{1.5, 0.0}, '{1.0, 2.5} != rq[0]);
    iq.push_back('{1, 2, 3});
    $display("%0d %0d", iq[0] == '{1, 2, 3}, iq[0] == '{3, 2, 1});
    p = '{3, 0.5};
    ps.push_back(p);
    $display("%0d %0d %0d", p == '{3, 0.5}, ps[0] == '{a: 3, r: 0.5}, ps[0] == p);
    q = '{4, 5};
    $display("%0d %0d", q == '{4, 5}, q != '{4});
    fa = '{1, 2};
    $display("%0d", fa == '{1, 2});
    s.c = new;
    s.c.v = 5;
    s.c.w.push_back(9);
    sa[1].c = s.c;
    sa[1].c.v++;
    $display("%0d %0d %0d %p", s.c.v, sa[1].c.v, s.c.w[0], sa[1].c.w);
  end
endmodule
