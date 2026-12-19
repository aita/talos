// an explicit extern constraint prototype needs a definition (18.5.1),
// even in a class that is never used
class A;
  rand int b;
  extern constraint c;
endclass
module t;
  initial $display("x");
endmodule
