// rejected: a static constructor (IEEE 1800-2017 8.7)
module top;
  class C;
    static function new();
    endfunction
  endclass
endmodule
