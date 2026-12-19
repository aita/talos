// containers have no relational operators: sorting an array of
// containers needs a with clause (7.12.2)
module top;
  int qq[$][$];
  initial qq.sort();
endmodule
