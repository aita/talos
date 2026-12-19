module top;
  integer i; reg [7:0] a, y; reg [3:0] c; wire [7:0] w = a;
  always @(*) begin y = 0; for (i = 0; i < 8; i = i + 1) y = y ^ w[i]; end
  always @* begin c = 0; for (i = 0; i < 8; i = i + 1) if (a[i]) c = c + 1; end
  initial begin a = 8'h07; #1 $display("%b %d", y, c); a = 8'h0f; #1 $display("%b %d", y,c); $finish; end
endmodule
