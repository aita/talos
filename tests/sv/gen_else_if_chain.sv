// A conditional generate directly nested in else (`else if`) is not a
// separate scope; named blocks in the chain are visible from the enclosing
// scope and unnamed ones share one genblk number (IEEE 1800-2017 27.5, 27.6).
module t;
  localparam int M = 2;
  if (M == 0) begin : g_zero
    int v = 0;
  end else if (M == 1) begin : g_one
    int v = 1;
  end else if (M == 2) begin : g_two
    int v = 2;
  end else begin : g_other
    int v = 3;
  end
  if (M == 5) begin
    int u = 0;
  end else if (M == 2) begin
    int u = 7;
  end
  initial #1 $display("%0d %0d", g_two.v, genblk2.u);
  initial #1 $display("%m");
endmodule
