// rejected: the same label twice in a block (IEEE 1800-2017 9.3.5)
module top;
  initial begin
    CHECK: assert (1);
    CHECK: assert (1);
  end
endmodule
