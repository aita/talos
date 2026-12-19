// rejected: two drivers of a uwire net (IEEE 1800-2017 6.6.2)
module top;
  uwire [3:0] w;
  assign w[1] = 1'b0;
  assign w[1] = 1'b1;
endmodule
