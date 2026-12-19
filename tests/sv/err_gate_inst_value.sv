// rejected: a gate instance hides an outer variable and has no value
// (IEEE 1800-2017 3.13, 23.9)
module top;
  integer i_g = 23;
  if (1) begin : g
    wire out;
    and i_g(out, 1'b1, 1'b1);
    initial $display("%0d", i_g);
  end
endmodule
