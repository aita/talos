// rejected: a class that (indirectly) extends itself (8.13)
module top;
  typedef class B;
  class A extends B; endclass
  class B extends A; endclass
  initial begin A a = new; end
endmodule
