// rejected: a `:final` class is extended (IEEE 1800-2023 8.20)
module t;
  class :final A; endclass
  class B extends A; endclass
  initial ;
endmodule
