// rejected: redefining the built-in method rand_mode (IEEE 1800-2017 18.8)
module top;
  class C;
    rand int x;
    function int rand_mode();
      return 1;
    endfunction
  endclass
endmodule
