// --std-v: the .v file is read as Verilog-2005, this file as SystemVerilog
// talos-flags: --std-v 1364-2005 tests/sv/std_v_mix.v
module t;
  logic [7:0] q;
  int unsigned n;
  legacy u(.d(8'd5), .q(q));
  initial begin
    n = 3;
    #1 $display("q=%0d n=%0d", q, n);
  end
endmodule
