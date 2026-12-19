// The implicit sensitivity of always_comb / always_latch is the longest
// static prefix of what they read (IEEE 1800-2017 9.2.2.2.1): a constant
// bit / part select watches only those bits, and a vector the block partly
// writes stays in the list for its other bits
module test;
  logic [7:0] d = 0;
  logic [2:0] part;
  logic bit_out;
  integer comb_runs = 0, latch_runs = 0;
  logic [1:0] a, b;
  logic [3:0] t, y;
  assign t[0] = a[0];
  assign t[3] = a[1];
  always_comb begin
    part = d[4:2];
    comb_runs = comb_runs + 1;
    $display("%0t comb part=%b", $time, part);
  end
  always_latch begin
    if (d[6]) bit_out = 1;
    latch_runs = latch_runs + 1;
    $display("%0t latch", $time);
  end
  always_comb begin
    t[2:1] = b;
    y = t;
  end
  initial begin
    a = 0;
    b = 0;
    #1 d[7] = 1;
    #1 d[2] = 1;
    #1 d[6] = 1;
    #1 d[1:0] = 2'b11;
    #1 b = 3;
    #1 a = 1;
    #1 $display("y=%b", y);
    a = 3;
    #1 $display("y=%b", y);
  end
endmodule
