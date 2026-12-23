// rejected: `:initial` on a constraint that overrides (IEEE 1800-2023 18.5.2)
module t;
  class A; rand int x; constraint c { x > 1; } endclass
  class B extends A;
    constraint :initial c { x > 2; }
  endclass
  initial ;
endmodule
