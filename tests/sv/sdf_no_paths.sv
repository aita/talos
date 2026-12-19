// talos-flags: --specify
// $sdf_annotate on a design without the annotated instances: each CELL
// whose INSTANCE is missing is reported (as in iverilog), the rest of the
// design runs unchanged
module top;
  reg a = 0;
  wire y = a;
  initial begin
    $sdf_annotate("tests/sv/sdf_cond.sdf", top);
    #1 a = 1;
    #1 $display("y=%b", y);
  end
endmodule
