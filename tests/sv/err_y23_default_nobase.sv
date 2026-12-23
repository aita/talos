// rejected: a default argument without a base class (IEEE 1800-2023 8.17)
module t;
  class A; function new(default); endfunction endclass
  initial ;
endmodule
