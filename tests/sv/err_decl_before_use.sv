// rejected: a net, variable or parameter is declared lexically before it
// is used (as in iverilog; --relaxed-declaration-order accepts this)
module top;
  initial begin
    v = 1;
    $display("%b", v);
  end
  reg v;
endmodule
