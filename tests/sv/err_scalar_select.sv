// rejected: a single bit has no dimension left to select (IEEE 1800-2017 7.4.6)
module top;
  localparam logic [1:0][3:0] M = 8'h3e;
  initial $display("%h", M[0][1][0]);
endmodule
