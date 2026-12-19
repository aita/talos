// $sscanf %d into variables wider and narrower than 32 bits
module t;
  longint l; integer i; reg [79:0] w; reg [7:0] b; int n;
  initial begin
    n = $sscanf("-5 -7 -9 -3", "%d %d %d %d", l, i, w, b);
    $display("%0d %0d %0d %0d %0d", n, l, i, $signed(w), $signed(b));
    $display("%h %h", l, w);
    n = $sscanf("+12 4294967301", "%d %d", l, w);
    $display("%0d %0d %0d", n, l, w);
  end
endmodule
