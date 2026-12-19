// soft constraints may not be specified on randc variables (18.5.14)
class A;
  randc bit [3:0] b;
  rand int c;
  constraint ok { soft c > 2; }
  constraint bad { soft b > 4; }
endclass
module t;
  initial $display("x");
endmodule
