// rejected: the reference event of $period is an edge (IEEE 1800-2017 31.4.4)
module top;
  wire CLK;
  reg n;
  specify
    $period(CLK, 10, n);
  endspecify
endmodule
