// force / release of elements of unpacked arrays of nets and variables
// with constant indices (IEEE 1800-2017 10.6.2), whole or through a
// constant select, alone or in a concatenation
// (.expect: iverilog 12 evaluates the value of a force of a part select
// only once and cannot force a word of a variable array.)
module test;
  wire [7:0] w [0:3];
  wire [3:0] m [1:0][0:1];
  reg  [7:0] r [0:3];
  reg  [7:0] src;
  wire [3:0] hi;
  assign w[0] = 8'h10;
  assign w[1] = 8'h11;
  assign w[2] = 8'h12;
  assign w[3] = src;
  assign m[0][0] = 4'h1;
  assign m[0][1] = 4'h2;
  assign m[1][0] = 4'h3;
  assign m[1][1] = 4'h4;
  assign hi = 4'h0;
  initial begin
    src = 8'h33;
    r[0] = 8'h00; r[1] = 8'h01; r[2] = 8'h02; r[3] = 8'h03;
    #1;
    force w[1] = 8'hAA;
    force w[3][3:0] = src[7:4];   // re-evaluated when src changes
    force m[1][0] = 4'hF;
    force r[2] = src;
    force {hi, w[0][7:4]} = 8'h5C;
    #1 $display("1: %h %h %h %h m=%h%h%h%h r=%h %h hi=%h", w[0], w[1], w[2], w[3], m[0][0], m[0][1], m[1][0], m[1][1], r[2], r[3], hi);
    src = 8'h96;
    r[2] = 8'h77;                 // the force wins
    #1 $display("2: %h %h r2=%h", w[3], w[1], r[2]);
    release w[1];
    release w[3][3:0];
    release r[2];                 // a variable keeps its forced value
    release m[1][0];
    #1 $display("3: %h %h %h r2=%h m10=%h w0=%h hi=%h", w[1], w[3], w[2], r[2], m[1][0], w[0], hi);
    r[2] = 8'h55;
    release {hi, w[0][7:4]};
    #1 $display("4: r2=%h w0=%h hi=%h", r[2], w[0], hi);
    force w[5] = 8'hEE;           // out of range: no effect
    force w[1'bx] = 8'hEE;
    #1 $display("5: %h %h %h %h", w[0], w[1], w[2], w[3]);
  end
endmodule
