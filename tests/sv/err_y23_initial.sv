// rejected: `:initial` on a method that overrides (IEEE 1800-2023 8.20)
module t;
  class A; virtual function int f(); return 1; endfunction endclass
  class B extends A;
    virtual function :initial int f(); return 2; endfunction
  endclass
  initial ;
endmodule
