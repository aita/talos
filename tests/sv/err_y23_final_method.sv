// rejected: a `:final` method is overridden (IEEE 1800-2023 8.20)
module t;
  class A; virtual function :final int f(); return 1; endfunction endclass
  class B extends A; endclass
  class C extends B;
    function int f(); return 2; endfunction
  endclass
  initial ;
endmodule
