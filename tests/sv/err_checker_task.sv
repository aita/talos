// a checker instance in a subroutine
checker c(untyped a, event e); p: assert property (@e a); endchecker
module t;
  bit x, k;
  task f; c u3(x, posedge k); endtask
  initial f;
endmodule
