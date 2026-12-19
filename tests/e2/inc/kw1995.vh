`begin_keywords "1364-1995"
module m1995;
  reg [3:0] signed, generate, genvar, localparam, logic;
  initial begin
    signed = 1; generate = 2; genvar = 3; localparam = 4; logic = 5;
    #1 $display("m1995 %0d %0d %0d %0d %0d", signed, generate, genvar, localparam, logic);
  end
endmodule
`end_keywords
