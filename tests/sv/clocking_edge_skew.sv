// edge-qualified clocking skews (IEEE 1800-2017 14.4)
module top;
  logic clk = 0;
  always #10 clk = ~clk;
  int d = 0;
  always #5 d = d + 1;
  int o1 = 0, o2 = 0, o3 = 0;
  clocking cb @(posedge clk);
    input negedge din = d;
    input negedge #2 dm2 = d;
    input posedge dp = d;
    output negedge o1;
    output negedge #3 o2;
  endclocking
  clocking cb2 @(clk);
    input posedge p2 = d;
    output negedge o3;
  endclocking
  always @(cb) $display("%0t cb din=%0d dm2=%0d dp=%0d", $time, cb.din, cb.dm2, cb.dp);
  always @(cb2) $display("%0t cb2 p2=%0d", $time, cb2.p2);
  always @(o1) $display("%0t o1=%0d", $time, o1);
  always @(o2) $display("%0t o2=%0d", $time, o2);
  always @(o3) $display("%0t o3=%0d", $time, o3);
  initial begin
    @(cb);
    cb.o1 <= 1;
    cb.o2 <= 2;
    cb.o1 <= ##1 5;
  end
  initial begin
    // drives at a negedge event (applied at once) and at a posedge event
    @(negedge clk);
    @(cb2);
    cb2.o3 <= 7;
    @(cb2);
    cb2.o3 <= 8;
    #30 $finish;
  end
endmodule
