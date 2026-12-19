// rejected: an elaboration $error (IEEE 1800-2017 20.11) in a generate
// branch that is built stops elaboration
module chk #(parameter int W = 4) ();
  if (W < 2) begin : g_bad
    $error("W=%0d must be at least 2", W);
  end
endmodule
module top;
  chk u0 ();
  chk #(1) u1 ();
endmodule
