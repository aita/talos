// Sequences with local variables used through .triggered and @(seq) in
// procedural code and in other assertions, cover sequence, and the names
// action blocks see: a property's local variables are not visible there (a
// module variable of the same name is) (IEEE 1800-2017 16.10, 16.13.6).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): element k
  logic [0:11] A = 12'b0100_1001_0000;
  logic [0:11] B = 12'b0010_0100_1000;
  int E[12] = '{0, 3, 4, 0, 5, 7, 6, 8, 9, 0, 0, 0};
  wire a = A[i], b = B[i];
  int e;
  assign e = E[i];
  int x = 77;

  // e goes up by one from a to b
  sequence s_step;
    int v;
    @(posedge clk) (a, v = e) ##1 (b && e == v + 1);
  endsequence

  always @(s_step) $display("%0t @s_step", $time);
  initial forever begin
    wait (s_step.triggered);
    $display("%0t s_step.triggered", $time);
    @(negedge clk);
  end

  c_step: cover sequence (s_step) $display("%0t c_step x=%0d", $time, x);

  property p_after;
    int x;
    @(posedge clk) (s_step.triggered, x = e) |=> (e != x, $display("%0t p_after x=%0d", $time, x));
  endproperty
  a_after: assert property (p_after) $display("%0t a_after pass x=%0d", $time, x);

  initial begin
    $assertvacuousoff;
    #120 $finish;
  end
endmodule
