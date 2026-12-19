// rejected: a hierarchical reference to an automatic variable (6.21)
module top;
  initial begin : blk
    automatic int value = 1;
    #1;
  end
  initial $display("%0d", blk.value);
endmodule
