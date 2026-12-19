// rejected: a statement label and a block name on the same block (IEEE 1800-2017 9.3.5)
module top;
  initial A: begin : B
  end
endmodule
