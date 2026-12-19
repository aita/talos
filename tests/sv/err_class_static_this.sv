// rejected: a static method using a non-static member (IEEE 1800-2017 8.10)
module top;
  class C;
    int x;
    static function int get();
      return x;
    endfunction
  endclass
endmodule
