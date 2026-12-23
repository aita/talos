// rejected: `:extends` on a constraint that overrides nothing (IEEE 1800-2023 18.5.2)
module t;
  class A; rand int x; endclass
  class B extends A;
    constraint :extends c { x > 1; }
  endclass
  initial ;
endmodule
