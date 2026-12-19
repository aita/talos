`include "defs.vh"
module tb;
  reg [7:0] a = 8'd100, b = 8'd57;
  wire [8:0] s;
  wire y;
  adder #(.W(8)) u(a, b, s);
  inv i(a[0], y);
  initial begin
    #1 $display("%s: %0d + %0d = %0d, inv=%b, WIDTH=%0d MODE=%0d", `GREETING, a, b, s, y, `WIDTH, `MODE);
  end
endmodule
module other_top;
  initial $display("other top");
endmodule
