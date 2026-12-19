// rejected: outside a parameterized class, `C::name` needs a specialization
// such as `C #(...)::name` (IEEE 1800-2017 8.25.1)
module top;
  class C #(int A = 1);
    localparam int B = A + 1;
  endclass
  initial $display(C::B);
endmodule
