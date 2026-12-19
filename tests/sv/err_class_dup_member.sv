// rejected: a class property and a method with the same name (IEEE 1800-2017 8.3)
module top;
  class C;
    int value;
    function int value();
      return 0;
    endfunction
  endclass
endmodule
