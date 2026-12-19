// Distribution of randomize() over the solution set: small groups of
// linked variables are drawn uniformly from all their solutions, and
// independent groups do not bias each other; get_randstate / set_randstate
// of objects and processes replay the same values.
module top;
  class Lt;
    rand bit [3:0] a, b;
    constraint c { a < b; }
  endclass
  class Mix;
    rand bit [31:0] addr;
    rand bit mode;
    rand bit [15:0] mask;
    constraint c1 { if (mode) addr[1:0] == 0; else { addr < 16; addr > 4; } }
    constraint c2 { $countones(mask) == 3; }
  endclass
  class Sum3;
    rand bit [2:0] x, y, z;
    constraint s { x + y + z == 7; }
  endclass
  class P;
    rand int v;
    rand bit [7:0] w;
    constraint c { v inside {[0:999]}; }
  endclass
  initial begin
    Lt lt = new;
    Mix mx = new;
    Sum3 s3 = new;
    P p1 = new, p2 = new;
    process pr;
    string st, st2;
    int a0, a14, b15, bad, modes, n7, xs[8];
    int c1, c2, c3;
    bit [31:0] u1, u2, u3, u4;
    // P(a == 0) = 15/120, P(a == 14) = 1/120, P(b == 15) = 15/120
    repeat (12000) begin
      void'(lt.randomize());
      if (lt.a >= lt.b) bad++;
      a0 += lt.a == 0;
      a14 += lt.a == 14;
      b15 += lt.b == 15;
    end
    $display("a<b bad=%0d a0_ok=%0d a14_ok=%0d b15_ok=%0d", bad, a0 > 1300 && a0 < 1700, a14 > 50 && a14 < 160, b15 > 1300 && b15 < 1700);
    // x + y + z == 7 over 3-bit values: 36 solutions, x == 7 in 1 of them
    repeat (7200) begin
      void'(s3.randomize());
      if (s3.x + s3.y + s3.z != 7) bad++;
      xs[s3.x]++;
    end
    $display("sum3 bad=%0d x0_ok=%0d x7_ok=%0d", bad, xs[0] > 1400 && xs[0] < 1800, xs[7] > 130 && xs[7] < 280);
    // a hard independent constraint does not bias the choice of mode
    repeat (600) begin
      void'(mx.randomize());
      if ($countones(mx.mask) != 3) bad++;
      modes += mx.mode;
    end
    $display("mix bad=%0d modes_ok=%0d", bad, modes > 240 && modes < 360);
    // object random state
    st = p1.get_randstate();
    repeat (5) begin void'(p1.randomize()); c1 = c1 * 31 + (p1.v ^ p1.w); end
    p1.set_randstate(st);
    repeat (5) begin void'(p1.randomize()); c2 = c2 * 31 + (p1.v ^ p1.w); end
    $display("object replay %0d", c1 == c2);
    // another object given the same state draws the same values
    p2.set_randstate(st);
    repeat (5) begin void'(p2.randomize()); c3 = c3 * 31 + (p2.v ^ p2.w); end
    $display("object copy of state %0d", c1 == c3);
    // process random state: $urandom and std::randomize
    pr = process::self();
    st2 = pr.get_randstate();
    u1 = $urandom;
    if (!std::randomize(u3) with { u3 < 1000; }) bad++;
    pr.set_randstate(st2);
    u2 = $urandom;
    if (!std::randomize(u4) with { u4 < 1000; }) bad++;
    $display("process replay %0d %0d", u1 == u2, u3 == u4);
    pr.srandom(7);
    u1 = $urandom;
    pr.srandom(7);
    u2 = $urandom;
    $display("process srandom %0d", u1 == u2);
  end
endmodule
