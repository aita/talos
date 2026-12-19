// Constrained randomization: constraint override in derived classes,
// pre/post_randomize, inline with, dynamic and fixed arrays (size, foreach,
// unique, sum), soft constraints, solve-before, dist weights, rand_mode and
// constraint_mode, unsatisfiable constraints, std::randomize.
module top;
  class Base;
    rand int unsigned x;
    rand bit [7:0] y;
    int pre_n, post_n;
    constraint cx { x < 100; }
    constraint cy { y > 10; }
    function void pre_randomize(); pre_n++; endfunction
    function void post_randomize(); post_n++; endfunction
  endclass
  class Der extends Base;
    rand bit [3:0] z;
    constraint cx { x inside {[200:210]}; }   // overrides Base::cx
    constraint cz { z == x[3:0]; }
  endclass
  class Arr;
    rand bit [7:0] d[];
    rand bit [3:0] f[4];
    rand int n;
    constraint cs { d.size() inside {[3:6]}; n == d.size(); }
    constraint ce { foreach (d[i]) { d[i] < 50; if (i > 0) d[i] > d[i-1]; } }
    constraint cf { unique {f}; foreach (f[i]) f[i] < 6; }
    constraint csum { d.sum() with (int'(item)) < 120; }
  endclass
  class Soft;
    rand bit [7:0] v, w;
    constraint s1 { soft v == 42; }
    constraint s2 { soft w == 7; }
  endclass
  class Order;
    rand bit flag;
    rand bit [7:0] val;
    constraint o1 { flag -> val == 0; solve flag before val; }
  endclass
  class Dist;
    rand bit [3:0] k;
    rand bit [3:0] m;
    constraint d1 { k dist {0 := 10, [1:3] := 10, 15 :/ 30}; }
    constraint d2 { m dist {[0:1] :/ 1, 2 := 3}; }
  endclass

  initial begin
    Base b = new; Der d = new; Arr a = new; Soft s = new; Order o = new; Dist ds = new;
    int bad, cnt0, cnt15, cnt1, flag1, mc[4];
    int sz[8];
    int x, y, r;
    bit [7:0] q;
    for (int i = 0; i < 200; i++) begin
      if (!b.randomize()) bad++;
      if (b.x >= 100 || b.y <= 10) bad++;
      if (!d.randomize()) bad++;
      if (d.x < 200 || d.x > 210 || d.z != d.x[3:0] || d.y <= 10) bad++;
    end
    $display("base pre=%0d post=%0d der pre=%0d post=%0d bad=%0d", b.pre_n, b.post_n, d.pre_n, d.post_n, bad);
    // inline with
    for (int i = 0; i < 100; i++) begin
      if (!b.randomize() with { x > 50; y == x + 1; }) bad++;
      if (b.x <= 50 || b.x >= 100 || b.y != b.x + 1) bad++;
    end
    $display("with bad=%0d", bad);
    // arrays
    for (int i = 0; i < 200; i++) begin
      int s;
      if (!a.randomize()) bad++;
      if (a.d.size() < 3 || a.d.size() > 6 || a.n != a.d.size()) bad++;
      sz[a.d.size()]++;
      s = 0;
      foreach (a.d[j]) begin
        s += a.d[j];
        if (a.d[j] >= 50) bad++;
        if (j > 0 && a.d[j] <= a.d[j-1]) bad++;
      end
      if (s >= 120) bad++;
      for (int j = 0; j < 4; j++) begin
        if (a.f[j] >= 6) bad++;
        for (int k = j+1; k < 4; k++) if (a.f[j] == a.f[k]) bad++;
      end
    end
    $display("arr bad=%0d sizes_all_seen=%0d", bad, sz[3] > 0 && sz[4] > 0 && sz[5] > 0 && sz[6] > 0);
    // soft
    if (!s.randomize()) bad++;
    $display("soft v=%0d w=%0d", s.v, s.w);
    if (!s.randomize() with { v != 42; }) bad++;
    $display("soft overridden v!=42:%0d w=%0d", s.v != 42, s.w);
    // solve before: flag is 50/50
    for (int i = 0; i < 400; i++) begin
      if (!o.randomize()) bad++;
      if (o.flag && o.val != 0) bad++;
      flag1 += o.flag;
    end
    $display("order flag1_ok=%0d bad=%0d", flag1 > 150 && flag1 < 250, bad);
    // dist
    for (int i = 0; i < 1000; i++) begin
      if (!ds.randomize()) bad++;
      if (!(ds.k inside {0, [1:3], 15})) bad++;
      if (ds.k == 0) cnt0++;
      if (ds.k == 15) cnt15++;
      if (ds.k == 1) cnt1++;
      if (ds.m > 2) bad++;
      mc[ds.m]++;
    end
    // weights: 0:10, 1..3: 10 each, 15: 30 -> 1/7, 1/7, 3/7
    $display("dist ok=%0d %0d %0d", cnt0 > 90 && cnt0 < 200, cnt1 > 90 && cnt1 < 200, cnt15 > 360 && cnt15 < 500);
    $display("dist2 ok=%0d %0d", mc[0] + mc[1] > 150 && mc[0] + mc[1] < 350, mc[2] > 650 && mc[2] < 850);
    // rand_mode / constraint_mode
    b.y = 5;
    b.y.rand_mode(0);
    b.cy.constraint_mode(0);
    if (!b.randomize()) bad++;
    $display("rand_mode y=%0d mode=%0d cmode=%0d", b.y, b.y.rand_mode(), b.cy.constraint_mode());
    b.rand_mode(0);
    b.x = 7;
    void'(b.randomize());
    $display("all off x=%0d", b.x);
    b.rand_mode(1);
    b.cy.constraint_mode(1);
    // unsat
    r = b.randomize() with { x > 200; };
    $display("unsat r=%0d", r);
    // std::randomize
    for (int i = 0; i < 100; i++) begin
      if (!std::randomize(x, y) with { x inside {[1:10]}; y == 2 * x; }) bad++;
      if (x < 1 || x > 10 || y != 2 * x) bad++;
    end
    r = randomize(q) with { q[1:0] == 2'b11; q > 200; };
    $display("std bad=%0d q_ok=%0d r=%0d", bad, q[1:0] == 3 && q > 200, r);
    $display("checksum %0d %0d %0d %0d %0d", cnt0, cnt15, flag1, x, q);
    $finish;
  end
endmodule
