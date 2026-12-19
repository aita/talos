// rejected: a task or function is visible in its whole scope, so a
// function T declared after a use of the outer type T in the same scope
// makes that use name the function (3.13, 13.4)
typedef logic [7:0] T;
module top;
  T x;
  function T;
    T = 0;
  endfunction
endmodule
