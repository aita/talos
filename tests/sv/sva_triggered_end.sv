// s.triggered read by a continuous assignment and always_comb: true from the
// match (Observed region) to the end of the time step; the readers see it
// go false in the next time step (IEEE 1800-2017 16.13.6)
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic a = 1;
  sequence s;
    @(posedge clk) a ##1 a;
  endsequence
  wire t = s.triggered;
  logic tc;
  always_comb tc = s.triggered;
  always @(t) if ($time > 0) $display("%0t t=%b", $time, t);
  always @(tc) if ($time > 0) $display("%0t tc=%b", $time, tc);
  initial begin
    #22 a = 0;
    #20 a = 1;
    #30 $finish;
  end
endmodule
