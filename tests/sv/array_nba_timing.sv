// Nonblocking assignment of a whole unpacked array with intra-assignment
// timing (IEEE 1800-2017 10.4.2), and whole-array copies of real arrays
module top;
  logic [7:0] m [2], n [2];
  logic [7:0] up [0:2], dn [2:0];
  real r [2], s [2], ra [2:0], rb [0:2];
  logic clk = 0;
  integer d = 3, k = 2;
  initial begin
    n[0] = 1; n[1] = 2;
    m[0] = 3; m[1] = 4;
    m <= n; n <= m;
    #1 $display("swap %0d %0d %0d %0d", m[0], m[1], n[0], n[1]);
    up[0] = 10; up[1] = 11; up[2] = 12;
    dn <= up;
    #1 $display("dir %0d %0d %0d", dn[2], dn[1], dn[0]);
    m <= #5 '{8'd7, 8'd8};
    #4 $display("t+4 %0d %0d", m[0], m[1]);
    #2 $display("t+6 %0d %0d", m[0], m[1]);
    m <= #(d) n;
    #2 $display("t+2 %0d %0d", m[0], m[1]);
    #2 $display("t+4 %0d %0d", m[0], m[1]);
    m <= @(posedge clk) '{8'd5, 8'd6};
    #1 $display("before %0d %0d", m[0], m[1]);
    clk = 1;
    #1 $display("after %0d %0d", m[0], m[1]);
    clk = 0;
    m <= repeat (k) @(posedge clk) n;
    #1 clk = 1;
    #1 clk = 0;
    #1 $display("repeat 1: %0d %0d", m[0], m[1]);
    clk = 1;
    #1 $display("repeat 2: %0d %0d", m[0], m[1]);
    s[0] = 1.5; s[1] = 2.5;
    r <= s;
    #1 $display("real %f %f", r[0], r[1]);
    ra[2] = 1.25; ra[1] = 2.25; ra[0] = 3.25;
    rb = ra;
    $display("real copy %f %f %f", rb[0], rb[1], rb[2]);
  end
endmodule
