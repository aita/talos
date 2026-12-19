// Immediate assertions treat any nonzero, known value as true (16.3):
// a multi-bit or real expression passes when it is nonzero.
module t;
  localparam int unsigned P = 7;
  int unsigned v = 6;
  logic [3:0] x4 = 4'b10x0, z4 = 4'b00x0;
  real r = 0.5, r0 = 0.0;
  initial begin
    assert (P) else $display("fail P");
    assert (v) $display("pass v"); else $display("fail v");
    assert (x4) $display("pass x4"); else $display("fail x4");
    assert (z4) $display("pass z4"); else $display("fail z4");
    assert (r) $display("pass r"); else $display("fail r");
    assert (r0) $display("pass r0"); else $display("fail r0");
    assert (P - 7) $display("pass 0"); else $display("fail 0");
  end
endmodule
