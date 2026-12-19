// talos-flags: --specify
// $sdf_annotate on a design without specify paths: the warning must not
// suggest enabling specify blocks when they are already enabled
module top;
  reg a = 0;
  wire y = a;
  initial begin
    $sdf_annotate("tests/sv/sdf_cond.sdf", top);
    #1 a = 1;
    #1 $display("y=%b", y);
  end
endmodule
