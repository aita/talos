// talos-flags: --specify
// SDF annotation of timing checks and INCREMENT delays; expected output
// derived by hand from tests/sv/sdf_tcheck.sdf (TIMESCALE 100ps, values
// scaled to the 1ns module unit / 100ps precision):
// - SETUP d (posedge clk) (5) sets the $setup limit from 3ns to 0.5ns:
//   d at 9, clk at 10 (interval 1ns) is no longer a violation
// - HOLD d (posedge clk) (25) raises the $hold limit from 2ns to 2.5ns
//   (clk at 20, d at 22: 2ns -> violation; with the original limit none)
// - IOPATH d y (INCREMENT 10 20): rise 1+1 = 2ns, fall 1+2 = 3ns (the
//   annotation at time 0 precedes the first update of y: x -> 0 at 3)
`timescale 1ns/100ps
module ff(input clk, input d, output y);
  assign y = d;
  specify
    (d => y) = 1;
    $setup(d, posedge clk, 3);
    $hold(posedge clk, d, 2);
  endspecify
endmodule
module top;
  reg clk = 0, d = 0; wire y;
  ff u(clk, d, y);
  initial begin
    $sdf_annotate("tests/sv/sdf_tcheck.sdf", top);
    $monitor("%0.1f d=%b y=%b", $realtime, d, y);
    #9 d = 1;
    #1 clk = 1;
    #5 clk = 0;
    #5 clk = 1;
    #2 d = 0;
    #5 $finish;
  end
endmodule
