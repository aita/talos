// a non-virtual class must override the pure constraints it inherits (18.5.2)
virtual class V;
  pure constraint c;
endclass
virtual class W extends V;
endclass
class D extends W;
  rand int x;
endclass
module t;
  initial $display("x");
endmodule
