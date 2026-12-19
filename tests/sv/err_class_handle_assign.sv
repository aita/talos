// rejected: a base class handle assigned to a derived class handle without
// $cast (8.16)
module top;
  class A; endclass
  class B extends A; endclass
  initial begin
    A a = new;
    B b;
    b = a;
  end
endmodule
