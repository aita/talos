// Design for the C VPI test (basic_vpi.c): hierarchy, arrays, parameters,
// user system tasks / functions, callbacks.
module sub #(parameter W = 4) (input clk, input [W-1:0] d, output reg [W-1:0] q);
  always @(posedge clk) q <= d;
endmodule

module top;
  parameter DEPTH = 4;
  localparam NAME = 8'd65;
  reg clk = 0;
  reg [7:0] count = 0;
  reg [7:0] poke = 0;
  wire [7:0] sum;
  integer i;
  reg [7:0] mem [0:DEPTH-1];
  wire [3:0] q;
  assign sum = count + 8'd1;
  sub #(.W(4)) u0 (.clk(clk), .d(count[3:0]), .q(q));
  genvar g;
  generate for (g = 0; g < 2; g = g + 1) begin : blk
    reg [3:0] r;
    always @(posedge clk) r <= count[3:0] + g;
  end endgenerate
  always #5 clk = ~clk;
  always @(posedge clk) count <= count + 1;
  initial begin
    for (i = 0; i < DEPTH; i = i + 1) mem[i] = i * 3;
    #1 $hello("start", count, sum, 42);
    #11;
    $display("t=%0t myadd=%0d", $time, $myadd(count, 8'd100));
    $setval(poke, 8'h5a);
    $display("t=%0t poke=%h", $time, poke);
    #30;
    $display("t=%0t count=%0d poke=%h mem2=%0d", $time, count, poke, mem[2]);
    $hello("end", q, blk[1].r);
    $finish;
  end
endmodule
