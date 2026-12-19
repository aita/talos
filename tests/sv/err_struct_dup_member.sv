// rejected: two struct members with the same name (IEEE 1800-2017 7.2)
module top;
  struct packed {
    logic a;
    logic a;
  } s;
endmodule
