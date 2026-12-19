// rejected: a positional argument after a named one (IEEE 1800-2017 13.5.4)
module top;
  task t(integer a, integer b = 0);
  endtask
  initial t(.a(2), 1);
endmodule
