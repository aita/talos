// checker instances where they are not allowed (IEEE 1800-2017 17.3)
checker c(untyped a, event e); p: assert property (@e a); endchecker
module t;
  bit x, k;
  always @(posedge k) for (int i = 0; i < 2; i++) c u1(x, posedge k);
endmodule
