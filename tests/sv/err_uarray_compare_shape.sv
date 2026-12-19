// rejected: equality of unpacked arrays of different shapes (7.6)
module top;
  int a[3], b[4];
  initial $display("%0d", a == b);
endmodule
