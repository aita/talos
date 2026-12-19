// A label on an assertion statement names a scope (IEEE 1800-2017 16.3,
// 9.3.5): blocks in its action blocks are reached through the label, %m
// names it, and a disable of the label ends the action block.
// iverilog 12 does not parse labelled assertions; Verilator 5.020 has no scope for them.
module top;
  int x = 1;
  initial begin
    chk: assert (x == 1) begin
      $display("pass %m");
      disable chk;
      $display("not reached");
    end else $display("fail");
    a2: assert (x == 1) begin : blk
      int v;
      v = 7;
    end
    a3: assert (x == 2) else begin : blk
      int v;
      v = 8;
    end
    $display("after %0d %0d", top.a2.blk.v, a3.blk.v);
  end
endmodule
