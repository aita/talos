// rejected: $ as the index of something that is not a queue (7.10.1)
module top;
  int d[] = '{1, 2};
  initial $display("%0d", d[$]);
endmodule
