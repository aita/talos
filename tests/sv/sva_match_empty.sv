// match items attached to a sequence that can match empty (IEEE 1800-2017
// 16.10, 16.11): (R, items) is R ##0 (1, items) (Annex F), so the items run
// at the end of each nonempty match of R and the empty match is dropped
// (an empty match fused with ##0 does not match, 16.9.2.1)
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int t = 0;
  always @(negedge clk) t <= t + 1;
  // tick k (time 10k+5): a, b
  logic [0:7] A = 8'b0110_0000;
  logic [0:7] B = 8'b0011_1000;
  wire a = A[t], b = B[t];
  property p;
    int x;
    @(posedge clk) (a[*0:1], x = t, $display("%0t item x=%0d", $time, x)) ##1 (b, $display("%0t b x=%0d", $time, x));
  endproperty
  c_p: cover property (p) $display("%0t cover", $time);
  // only an empty match: never matches
  c_e: cover sequence (@(posedge clk) (a[*0], $display("never"))) $display("never matched");
  initial #80 $finish;
endmodule
