// rejected: the notifier of a timing check is a variable (IEEE 1800-2017 31.6)
module top(input C, D);
  wire n;
  specify
    $setup(D, posedge C, 10, n);
  endspecify
endmodule
