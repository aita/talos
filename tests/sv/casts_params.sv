module t #(parameter int W = 12);
  localparam int H = W / 2;
  logic [W-1:0] a;
  logic [5:0] n;
  logic signed [7:0] sb;
  initial begin
    a = W'(40);
    n = 6'(31 - 2);
    sb = -8'sd3;
    $display("%0d %0d %0d", a, n, H);
    $display("%0d %0d", signed'(4'b1111), unsigned'(sb));
    $display("%0d", int'(sb) * 2);
  end
endmodule
