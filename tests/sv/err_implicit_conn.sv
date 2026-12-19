// rejected: an implicit .name connection needs a net or variable of that
// name; it does not declare an implicit net (IEEE 1800-2017 23.3.2.3)
module M(output o);
  assign o = 1;
endmodule
module top;
  M i_m(.o);
endmodule
