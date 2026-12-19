// rejected: a call resolves its name in the whole scope: the later local
// variable hides the function of the compilation unit (IEEE 1800-2017 23.8)
function integer value;
  value = 0;
endfunction
module top;
  initial value();
  integer value;
endmodule
