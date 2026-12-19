// Elaboration severity tasks (IEEE 1800-2017 20.11): $info / $warning as
// module and generate items report while their scope is elaborated (only
// in the generate branches built), before the simulation starts.
module chk #(parameter int W = 4) ();
  if (W > 8) begin : g_wide
    $warning("W=%0d is wider than 8 in %m", W);
  end else begin : g_ok
    $info("W=%0d", W);
  end
  if (W < 2) $error("W must be at least 2");
endmodule
module t;
  chk u0 ();
  chk #(16) u1 ();
  initial $display("run");
endmodule
