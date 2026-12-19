// A reversed constant part-select in a branch that a constant condition
// never takes is not an error (the generic code of real designs relies on it).
module t;
  localparam int A = 1, B = 2;
  logic [7:0] x = 8'hA5;
  logic [7:0] y;
  initial begin
    if (A > B) y = x[A:B];
    else y = x[B:A];
    $display("%0d", y);
    if (B < A) begin
      y = x[A:B];
    end
    $display("%0d", y);
  end
endmodule
