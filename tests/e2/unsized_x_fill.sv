// an unsized literal whose leftmost bit is x or z fills the whole width of
// its context, not only 32 bits (IEEE 1364-2005 3.5.1)
module top;
  reg [127:0] v2;
  reg [63:0] a;
  reg [39:0] b;
  initial begin
    v2 = 128'h1234_0000_0000_0000_0000_0000_0000_0001;
    a = 'bx;
    b = 'hz;
    $display("%h %h", a, b);
    $display("%b", 'hx != v2);
    a = 'bx1;
    $display("%h", a);
    a = 'b0;
    $display("%h", a);
    $display("%h", 'hx + 64'd0);
    a = 'hz5;
    $display("%h", a);
  end
endmodule
