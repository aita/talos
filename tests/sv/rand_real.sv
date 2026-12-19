// real values in constraints (IEEE 1800-2023 18.3, 18.4)
class C;
  rand int x;
  rand real r;
  rand real s;
  real lim = 10.5;
  constraint c1 { x > 0; x < lim; }
  constraint c2 { r >= 1.5; r <= 2.5; }
  constraint c3 { r * 2 > x; }
  constraint c4 { s == r / 4 + x; }
endclass
class D;
  rand real a, b;
  rand bit [3:0] n;
  constraint c { a inside {[-1.0 : -0.5], [2 : 3]}; b > a + 10.0; b < a + 10.25; n == int'(a * 2); }
endclass
module top;
  C c = new;
  D d = new;
  real v;
  int ok;
  initial begin
    ok = 1;
    repeat (20) begin
      if (!c.randomize()) $display("FAIL");
      if (!(c.x > 0 && c.x < 10.5 && c.r >= 1.5 && c.r <= 2.5 && c.r * 2 > c.x && c.s == c.r / 4 + c.x)) ok = 0;
    end
    $display("C ok=%0d", ok);
    repeat (20) begin
      if (!d.randomize()) $display("FAIL");
      if (!((d.a >= -1.0 && d.a <= -0.5 || d.a >= 2 && d.a <= 3) && d.b > d.a + 10.0 && d.b < d.a + 10.25 && d.n == 4'(int'(d.a * 2)))) begin
        ok = 0;
        $display("bad %f %f %0d", d.a, d.b, d.n);
      end
    end
    $display("D ok=%0d", ok);
    if (!std::randomize(v) with { v > 0.25; v < 0.5; }) $display("FAIL");
    $display("v ok=%0d", v > 0.25 && v < 0.5);
    if (!c.randomize() with { r == 2.0; x == 3; }) $display("FAIL");
    $display("%0d %f %f", c.x, c.r, c.s);
    // no solution: values unchanged, randomize() returns 0
    if (c.randomize() with { r > 3.0; }) $display("FAIL");
    $display("%0d %f %f", c.x, c.r, c.s);
  end
endmodule
