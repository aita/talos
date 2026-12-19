module adder #(parameter W = 4) (input [W-1:0] a, b, output [W:0] s);
  assign s = a + b;
endmodule
