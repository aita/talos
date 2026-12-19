// Design for the VPI test ext_vpi.c: the vpiShortIntVal / vpiLongIntVal /
// vpiShortRealVal / vpiRawTwoStateVal / vpiRawFourStateVal formats and
// vpi_get_value_array / vpi_put_value_array, vpi_put_value with
// vpiStrengthVal, forcing elements of unpacked arrays (of nets also with
// force statements), refused callbacks and
// vpi_control(vpiReset).
module top;
  logic [15:0] w16 = 16'h8001;
  logic signed [63:0] big = -5;
  logic [69:0] wide = 70'h2_0000_0000_0000_0001;
  logic [3:0] fx = 4'b1x0z;
  real rr = 2.5;
  logic [7:0] mem [0:3];
  logic [7:0] grid [2][3];
  logic [5:0] cnt = 0;
  logic [1:0] sv = 2'b00;
  wire (weak1, weak0) wk = 1'b1;
  tri1 [1:0] t2;
  wire [7:0] nw [0:1];
  assign nw[0] = 8'h01;
  assign nw[1] = 8'h02;
  always #1 cnt <= cnt + 1;
  initial begin
    for (int i = 0; i < 4; i++) mem[i] = 8'h10 + i;
    for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) grid[i][j] = 8'(i * 16 + j);
    #1 $ext_fmt;
    #1 $display("after fmt: w16=%h big=%0d wide=%h fx=%b rr=%g", w16, big, wide, fx, rr);
    $ext_arrays;
    $display("mem %h %h %h %h", mem[0], mem[1], mem[2], mem[3]);
    $display("grid %h %h %h / %h %h %h", grid[0][0], grid[0][1], grid[0][2], grid[1][0], grid[1][1], grid[1][2]);
    $ext_strength;
    $display("sv=%b", sv);
    $ext_force_elem;
    #1 mem[1] = 8'h77;
    mem[2] = 8'h66;
    #1 $display("forced: mem %h %h %h %h", mem[0], mem[1], mem[2], mem[3]);
    $ext_release_elem;
    #1 $display("released: mem %h %h %h %h", mem[0], mem[1], mem[2], mem[3]);
    mem[1] = 8'h88;
    #1 $display("rewritten: mem %h %h %h %h", mem[0], mem[1], mem[2], mem[3]);
    force nw[1] = 8'hf0;
    $ext_force_net;
    #1 $display("net forced: %h %h", nw[0], nw[1]);
    $ext_release_net;
    #1 $display("vpi released: %h %h", nw[0], nw[1]);
    release nw[1];
    #1 $display("released: %h %h", nw[0], nw[1]);
    $ext_refuse;
    $finish;
  end
endmodule
