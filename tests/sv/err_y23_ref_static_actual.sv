// rejected: an automatic actual of a `ref static` argument (IEEE 1800-2023 13.5.2)
module t;
  task automatic f(ref static int r); r = 1; endtask
  task automatic g; int x; f(x); endtask
  initial g;
endmodule
