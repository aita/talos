// randc variables are not allowed in solve-before constraints (18.5.10)
class B;
  randc bit [3:0] r;
endclass
class A extends B;
  rand bit s;
  constraint c { solve s before r; }
endclass
module t;
  initial $display("x");
endmodule
