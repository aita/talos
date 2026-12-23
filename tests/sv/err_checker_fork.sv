// a checker instance in a fork-join block (IEEE 1800-2017 17.3)
checker c(untyped a, event e); p: assert property (@e a); endchecker
module t;
  bit x, k;
  initial fork c u2(x, posedge k); join
endmodule
