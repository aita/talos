// rejected: `:extends` on a method that overrides nothing (IEEE 1800-2023 8.20)
module t;
  class A; function int g(); return 1; endfunction endclass
  class B extends A;
    virtual function :extends int f(); return 2; endfunction
  endclass
  initial ;
endmodule
