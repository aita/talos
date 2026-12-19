// rejected: an instance constant is assigned only in the constructor
// (IEEE 1800-2017 8.19)
module top;
  class C;
    const int k;
    function new;
      k = 1;
    endfunction
    function void set;
      k = 2;
    endfunction
  endclass
endmodule
