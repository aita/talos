// rejected: the actual argument of a local output formal must be a local
// variable (IEEE 1800-2017 16.8.2)
module top;
  logic clk = 0, a;
  int data, result;
  sequence s_get(local output int r);
    (a, r = data);
  endsequence
  assert property (@(posedge clk) s_get(result));
endmodule
