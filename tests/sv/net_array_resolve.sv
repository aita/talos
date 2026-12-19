// Elements of unpacked arrays of nets driven by several continuous
// assignments (element and whole-array assignments, drive strengths) are
// resolved like nets (IEEE 1800-2017 6.5, 28.11)
module test;
  wire driven [0:1];
  wire resolved [0:1];
  wire [1:0] multi [0:2];
  wand wa [0:1];
  reg [1:0] r;
  assign (weak1, weak0) driven = '{1'b1, 1'b0};
  assign resolved[0] = 1'b0;
  assign resolved[1] = 1'b1;
  assign (weak1, weak0) resolved = '{1'b1, 1'b0};
  assign multi[0] = r;
  assign multi[0] = 2'b01;
  assign multi[1] = 2'bz1;
  assign multi[1] = 2'b0z;
  assign (pull1, pull0) multi[2] = r;
  assign wa[0] = r[0];
  assign wa[0] = r[1];
  assign wa[1] = 1'b1;
  initial begin
    r = 2'b01;
    #1 $display("%v %v %v %v", driven[0], driven[1], resolved[0], resolved[1]);
    $display("%b %b %b %b %b", multi[0], multi[1], multi[2], wa[0], wa[1]);
    $display("%v %v", multi[2], wa[0]);
    r = 2'b11;
    #1 $display("%b %b %b", multi[0], multi[2], wa[0]);
  end
endmodule
