// foreach constraints with several loop variables (IEEE 1800-2017 18.5.8.1)
class C;
  rand bit [7:0] m[3][4];
  rand bit [3:0][7:0] p;
  rand int d[];
  int fixed2[2][3];
  constraint c1 { foreach (m[i, j]) m[i][j] == i * 10 + j; }
  constraint c2 { foreach (p[k, b]) p[k][b] == (k + b) % 2; }
  constraint c3 { d.size() == 2; foreach (d[i]) d[i] == fixed2[i][2] + 1; }
endclass
class D;
  rand bit [3:0] a[2][3];
  constraint c { foreach (a[i, j]) { a[i][j] > 2; a[i][j] < 6; }
                 foreach (a[i, j]) if (j > 0) a[i][j] > a[i][j - 1]; }
endclass
module top;
  C c = new;
  D d = new;
  initial begin
    c.fixed2 = '{'{1, 2, 3}, '{4, 5, 6}};
    if (!c.randomize()) $display("FAIL");
    foreach (c.m[i, j]) $write("%0d ", c.m[i][j]);
    $display("");
    $display("p=%h", c.p);
    $display("d=%p", c.d);
    // an empty loop variable: no loop over that dimension
    if (!c.randomize() with { foreach (m[, j]) m[0][j] == j; }) $display("FAIL2");
    $display("%p", c.m[0]);
    repeat (3) begin
      if (!d.randomize()) $display("FAIL3");
      $display("%p", d.a);
    end
  end
endmodule
