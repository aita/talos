// rejected: covergroup extends of a covergroup the base class does not have (IEEE 1800-2023 19.4.1)
module t;
  class A; int x; endclass
  class B extends A;
    covergroup extends cg; coverpoint x; endgroup
  endclass
  initial ;
endmodule
