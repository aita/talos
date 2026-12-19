module dff(input clk, input d, input clr, input set, output reg q);
  always @(clr or set)
    if (clr) assign q = 1'b0;
    else if (set) assign q = 1'b1;
    else deassign q;
  always @(posedge clk) q <= d;
endmodule
module t;
  reg clk = 0, d = 0, clr = 0, set = 0;
  wire q;
  dff u(clk, d, clr, set, q);
  always #5 clk = ~clk;
  reg [3:0] v, pv;
  initial begin
    $monitor("%0t d=%b clr=%b set=%b q=%b v=%h", $time, d, clr, set, q, v);
    v = 1;
    #7 d = 1;
    #10 clr = 1;
    #10 clr = 0; d = 0;
    #10 set = 1;
    #10 set = 0;
    pv = 4'h9;
    #10 assign v = pv;
    #1 v = 0;
    #5 d = 1; pv = 4'hc;
    #1 force v = 4'hf;
    #1 release v;
    #1 deassign v;
    #1 v = 4'h2;
    #10 $finish;
  end
endmodule
