// rejected: a stream wider than its target (IEEE 1800-2017 11.4.14)
module top;
  int a = 1, b = 2, c = 3;
  initial begin
    int d = {<<{a, b, c}};
  end
endmodule
