// rejected: a static constant property is assigned only by its declaration
// (IEEE 1800-2017 8.19)
module top;
  class C;
    const static int value = 42;
    static function void w;
      value = 1;
    endfunction
  endclass
endmodule
