// rejected: an argument with the name of an argument of the base class (IEEE 1800-2023 8.17)
module t;
  class A; function new(int a); endfunction endclass
  class B extends A;
    function new(int a, default); super.new(default); endfunction
  endclass
  initial ;
endmodule
