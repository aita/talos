// rejected: a `ref` argument in a fork-join_none (IEEE 1800-2017 9.3.2)
module t;
  task automatic f(ref int r);
    fork r = 1; join_none
  endtask
  int v;
  initial f(v);
endmodule
