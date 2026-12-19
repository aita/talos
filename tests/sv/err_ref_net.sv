// rejected: a net passed by reference (IEEE 1800-2017 13.5.2)
module top;
  wire w;
  task automatic t(ref logic x);
    x = 1;
  endtask
  initial t(w);
endmodule
