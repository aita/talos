// rejected: a `:final` constraint is overridden (IEEE 1800-2023 18.5.2)
module t;
  class A; rand int x; constraint :final c { x > 1; } endclass
  class B extends A;
    constraint c { x > 2; }
  endclass
  initial ;
endmodule
