// Clocking blocks (IEEE 1800-2017 14): input sampling with #1step, #0 and
// #d skews, the clocking block event @(cb) (triggered in the Observed
// region, after the NBA updates of the time step), synchronous drives with
// output skews and ##n, selects of clockvars, ##n / ##0 cycle delays with
// the default clocking, a clockvar of an expression, a second clocking block
`timescale 1ns/1ns
module top;
  logic clk = 0;
  logic [7:0] a = 0, d = 0, z = 0;
  logic [7:0] o1, o2;
  logic [3:0] n;
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 1;
  always @(posedge clk) z <= z + 3;
  initial forever #3 d = d + 1;

  default clocking cb @(posedge clk);
    default input #1step output #0;
    input a;
    input #2 d;
    input #0 z;
    input sum = a + z;
    output o1;
    output #2 o2;
    output #1 nib = n;
  endclocking

  clocking cbn @(negedge clk);
    input #1 a;
  endclocking

  always @(o1) $display("%0t: o1=%h", $time, o1);
  always @(o2) $display("%0t: o2=%h", $time, o2);
  always @(n) $display("%0t: n=%h", $time, n);

  initial begin
    repeat (4) begin
      @(cb);
      $display("%0t: cb.a=%0d a=%0d cb.d=%0d d=%0d cb.z=%0d z=%0d cb.sum=%0d", $time, cb.a, a, cb.d, d, cb.z, z, cb.sum);
    end
    // the clocking event occurred in this time step: the current cycle
    cb.o1 <= 8'h11;
    cb.o2 <= 8'h22;
    #3;
    // not at a clocking event: at the next one
    cb.o1 <= 8'h33;
    @(posedge clk) $display("%0t: posedge o1=%h", $time, o1);
    #0 $display("%0t: #0 o1=%h", $time, o1);
    @(cbn) $display("%0t: cbn.a=%0d a=%0d", $time, cbn.a, a);
    ##0 $display("%0t: ##0 waited", $time);
    ##0 $display("%0t: ##0 no wait", $time);
    ##1 $display("%0t: ##1", $time);
    #1 ##1 $display("%0t: #1 ##1", $time);
    cb.o1 <= ##2 8'h01;
    cb.o1 <= ##1 8'h02;
    cb.nib <= 4'h3;
    ##3;
    $display("%0t: after ##3", $time);
    cb.o1[3:0] <= 4'hc;
    cb.o1[7:4] <= ##1 4'ha;
    cb.nib[0] <= 1'b0;
    repeat (2) @(cb);
    begin
      int k = 2;
      ##(k) $display("%0t: ##(k)", $time);
    end
    $finish;
  end
endmodule
