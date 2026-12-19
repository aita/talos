// && and || with a real operand and an integral operand that is x: the
// integral operand is tested on its own (x stays unknown), it is not
// converted to real (where x would become 0.0)
module top;
  reg [1:0] v;
  real r;
  reg q;
  initial begin
    r = 1.5;
    $display("%b %b %b %b", r && v[1], r && 1'bx, 1'bx && r, r || 1'bx);
    q = r && v[1];
    $display("%b", q);
    r = 0.0;
    $display("%b %b %b", r || v[1], r && v[1], v[0] || r);
    v = 2'b10;
    $display("%b %b", r || v[1], (r + 1.0) && v[0]);
  end
endmodule
