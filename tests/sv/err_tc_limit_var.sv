// rejected: a timing check limit is a constant expression (IEEE 1800-2017 31.3)
module top;
  wire CLK;
  integer limit = 10;
  reg n;
  specify
    $period(posedge CLK, limit, n);
  endspecify
endmodule
