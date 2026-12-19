// rejected: a typed constructor of a base class assigned to a derived class handle (8.8)
module top;
  class base; endclass
  class derived extends base; endclass
  derived d;
  initial d = base::new;
endmodule
