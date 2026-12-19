// rejected: a constant function calls only constant functions of its module
// or of a package (IEEE 1800-2017 13.4.3)
module m1;
  function integer f1(input integer i);
    f1 = i + 1;
  endfunction
endmodule
module top;
  function integer f2(input integer i);
    f2 = m1.f1(i);
  endfunction
  localparam p = f2(1);
endmodule
