// VCD dump control (IEEE 1800-2017 §21.7): $dumpvars levels and scopes,
// $dumpoff / $dumpon / $dumpall / $dumpflush. The test reads its own dump
// file back. Expected output checked by hand against the standard and
// against iverilog's VCD for the same design (same values and sections;
// iverilog orders the value lines and scopes differently):
// - $dumpvars(1, top) dumps only the variables of top (not s.*), and
//   $dumpvars(0, top.s.u) adds everything in and below top.s.u
// - the dump starts at the end of the time step of the $dumpvars call
// - $dumpoff writes x for every variable; changes are not dumped until
//   $dumpon, which writes the current values; $dumpall writes all values
module inner; reg [1:0] deep = 2; endmodule
module sub(input [3:0] a, output reg [3:0] b);
  reg x;
  always @(a) begin b = a + 1; x = a[0]; end
  inner u();
endmodule
module top;
  reg [3:0] a = 0; wire [3:0] b; real r = 1.5; integer i = 3; reg [7:0] w = 8'b0000_1x01;
  sub s(.a(a), .b(b));
  integer fd, n; string line;
  initial begin
    $dumpfile("talos_dump_ctrl.vcd");
    $dumpvars(1, top);
    $dumpvars(0, top.s.u);
    #5 a = 3;
    #5 $dumpoff;
    #5 a = 4;
    #5 $dumpon;
    #5 a = 5; r = 2.5;
    #5 $dumpall;
    #5 a = 6; w = 8'bzzzz_0000;
    #1 $dumpflush;
    fd = $fopen("talos_dump_ctrl.vcd", "r");
    n = 0;
    while ($fgets(line, fd)) begin
      n++;
      // skip $date and $version
      if (n > 6) $write("%s", line);
    end
    $fclose(fd);
  end
endmodule
