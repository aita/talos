// rejected: an override specifier on a method that is not virtual (IEEE 1800-2023 8.20)
module t;
  class A;
    function :initial int f(); return 1; endfunction
  endclass
  initial ;
endmodule
