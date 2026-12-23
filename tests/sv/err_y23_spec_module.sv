// rejected: an override specifier outside a class (IEEE 1800-2023 8.20)
module t;
  function :final int f(); return 1; endfunction
  initial ;
endmodule
