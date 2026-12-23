// rejected: `default` as an argument outside a base constructor call (IEEE 1800-2023 8.17)
module t;
  class A; function new(int a); endfunction endclass
  A x = new(default);
  initial ;
endmodule
