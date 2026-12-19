module top;
  logic [7:0] a = 8'hA5;
  initial $display("%h", {{0{a}}, {0{a}}});
endmodule
