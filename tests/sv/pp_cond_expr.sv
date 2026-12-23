// conditional compilation expressions (IEEE 1800-2023 22.6)
`define A
`define B 1
module t;
  initial begin
`ifdef (A && !C)
    $display("1 ok");
`else
    $display("1 BAD");
`endif
`ifndef (A && C)
    $display("2 ok");
`endif
`ifdef C
    $display("3 BAD");
`elsif (C || (A <-> B))
    $display("3 ok");
`elsif (this is never looked at)
    $display("3 BAD");
`endif
`ifdef ( // several lines
        C -> A
        && /* comment */ B )
    $display("4 ok, line %0d", `__LINE__);
`endif
`ifdef C
  `ifdef (also ( skipped
  `elsif (
  `endif
    $display("5 BAD");
`else
    $display("5 ok");
`endif
`ifdef(!A)
    $display("6 BAD");
`elsif(!C)
    $display("6 ok");
`endif
`define SHOW(x) `ifdef (B && !C) $display(x); `endif
    `SHOW("7 ok")
  end
endmodule
