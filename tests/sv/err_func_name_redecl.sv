// rejected: a variable with the name of its function (IEEE 1800-2017 13.4.1)
module top;
  function integer f(input integer a);
    integer f;
    f = a;
  endfunction
endmodule
