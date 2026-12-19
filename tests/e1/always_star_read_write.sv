module t;
  reg [7:0] t = 0, a = 0, y;
  always @* begin y = t + a; t = 5; end
  initial begin
    a = 1; #1 $display("%0d %0d", y, t);
    t = 10; #1 $display("%0d %0d", y, t);
    a = 2; #1 $display("%0d %0d", y, t);
  end
endmodule
