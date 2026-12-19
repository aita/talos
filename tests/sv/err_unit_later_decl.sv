// rejected: a compilation-unit variable declared after the module is not
// visible in it (IEEE 1800-2017 3.12.1); nothing else is named so
module top;
  initial $display("%0d", later_var);
endmodule

int later_var = 3;
