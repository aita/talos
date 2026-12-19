// rejected: an out-of-block method that does not match its prototype (IEEE 1800-2017 8.24)
module top;
  class C;
    extern function void f(input logic [7:0] a);
  endclass
  function void C::f(input logic [3:0] a);
  endfunction
endmodule
