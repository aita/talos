// rejected: a specparam is a module item, not a generate item (IEEE 1800-2017 A.1.4)
module top;
  if (1) begin : g
    specparam d = 1;
  end
endmodule
