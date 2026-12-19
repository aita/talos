// rejected: the limit of $hold is not negative (IEEE 1800-2017 31.3.2)
module top(input C, D);
  reg n;
  specify
    $hold(posedge C, D, -1, n);
  endspecify
endmodule
