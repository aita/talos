// casts are like assignments (6.24.1): the operand is evaluated in the
// width of the cast; a real cast to a signed type is signed
module t;
  logic [7:0] a = 200, b = 100;
  typedef logic [15:0] h_t;
  real r = -2.5;
  initial begin
    $display("%0d %0d %0d", int'(a + b), h_t'(a + b), 16'(a + b));
    $display("%0d %0d", signed'(a + b), unsigned'(a + b));
    $display("%b %b", 4'(3'b101 + 3'b011), 4'(3'b111) + 1'b1);
    $display("%0d %0d %0d", int'(r), int'(-2.5), longint'(-7.9));
    $display("%0d", shortint'(r * 3));
  end
endmodule
