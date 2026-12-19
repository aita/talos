// rejected: a member the class does not have (8.4)
module top;
  class A; int x; endclass
  initial begin
    A a = new;
    a.y = 1;
  end
endmodule
