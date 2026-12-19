// force / release / assign / deassign of concatenations (IEEE 1800-2017
// 10.6): each operand is forced with its bits of the value, which follows
// the operands of the right-hand side; operands with a constant select that
// is unknown or an element index out of range are skipped
module test;
  wire [3:0] hi, lo;
  wire [3:0] arr [1:0];
  wire [3:0] value = 4'ha;
  reg [3:0] rh, rl, src;
  assign hi = 4'h1;
  assign lo = 4'h2;
  assign arr[0] = 4'h6;
  assign arr[1] = 4'h9;
  initial begin
    src = 4'h3;
    #1 force {hi, lo[2:1], value[3]} = {src, 3'b101};
    #1 $display("%h %b %b", hi, lo, value);
    src = 4'hc;
    #1 $display("%h %b %b", hi, lo, value);
    release {hi, value[3]};
    #1 $display("%h %b %b", hi, lo, value);
    release lo;
    force {hi, arr[2], lo} = 12'habc;
    #1 $display("%h %h %h %h", hi, lo, arr[0], arr[1]);
    release {arr[-1], hi, value[1'bx], lo};
    force value[1'bz] = 1'b0;
    #1 $display("%h %h %h", hi, lo, value);
    assign {rh, rl} = {src, 4'h5};
    #1 $display("%h %h", rh, rl);
    src = 4'h7;
    #1 $display("%h %h", rh, rl);
    deassign {rh, rl};
    rh = 4'h0;
    #1 $display("%h %h", rh, rl);
  end
endmodule
