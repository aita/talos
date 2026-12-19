// a width or type cast evaluates its operand as if assigned to a variable
// of that type (IEEE 1800-2017 6.24.1): the cast width is the context of
// the operand; the signedness of a width cast passes through
module top;
  typedef logic [3:0] T;
  typedef logic signed [5:0] S;
  reg [0:0] i2;
  reg [1:0] a;
  reg signed [1:0] sa;
  initial begin
    i2 = 0;
    a = 3;
    sa = -1;
    $display("%b %b %b %b", 4'(i2 - 1), T'(i2 - 1), S'(a + 1), S'(sa));
    $display("%b %b %b", 4'(a + a), 6'(sa), 2'(a + 1'b1));
    $display("%0d %0d", $bits(4'(i2)), $bits(T'(a)));
  end
endmodule
