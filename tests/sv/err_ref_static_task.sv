// rejected: an argument by reference of a static task (IEEE 1800-2017 13.5.2)
module top;
  int v;
  task t(ref int x);
    x = 1;
  endtask
  initial t(v);
endmodule
