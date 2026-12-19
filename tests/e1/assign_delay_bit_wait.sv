// A wait on a bit of a net updated by a delayed continuous assignment
// wakes at the update, also when nothing else runs in that time slot.
module top;
  reg [1:0] a = 1;
  wire [1:0] w;
  assign #5 w = a;
  always @(w[0]) $display("%0t w0=%b", $time, w[0]);
  always @(posedge w[1]) $display("%0t w1 rose", $time);
  initial begin
    #10 a = 0;
    #10 a = 2;
    #10 a = 3;
    #10 $finish(0);
  end
endmodule
