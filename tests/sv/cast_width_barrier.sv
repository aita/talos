// a size or type cast fixes the width of its operand's operators: the
// surrounding context does not widen them again
module top;
  logic [3:0] x = 14, y = 0, z = 10;
  typedef logic [3:0] nib_t;
  localparam W = 4;
  initial begin
    $display("%0d %0d", 4'(x + y + z) != 8, 4'(x + z));
    $display("%0d %0d", W'(x + z) == 8, nib_t'(x + z) == 8);
    $display("%0d", 8'(4'(x + z)) + 8'd0);
  end
endmodule
