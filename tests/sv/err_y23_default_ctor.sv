// rejected: a constructor without `default` in a class extended with (default) (IEEE 1800-2023 8.17)
module t;
  class A; function new(int a); endfunction endclass
  class B extends A(default);
    function new(int b); endfunction
  endclass
  initial ;
endmodule
