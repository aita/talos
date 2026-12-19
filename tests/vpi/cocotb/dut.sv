// DUT for the cocotb tests (test_dut.py): a counter, a registered adder,
// a submodule, a generate loop and a memory.
`timescale 1ns/1ps
module adder #(parameter W = 8) (input clk, input [W-1:0] a, input [W-1:0] b, output reg [W:0] s);
  always @(posedge clk) s <= a + b;
endmodule

module dep_count (input clk, input r, output reg [3:0] n);
  initial n = 0;
  always @(posedge clk) if (r === 1'b1) n <= n + 1;
endmodule

module dut #(parameter WIDTH = 8) (
  input clk,
  input rst,
  input en,
  input [WIDTH-1:0] a,
  input [WIDTH-1:0] b,
  output reg [WIDTH-1:0] count,
  output [WIDTH:0] sum,
  output wire [WIDTH-1:0] comb_and
);
  reg [7:0] mem [0:15];
  reg [7:0] rdata;
  reg [3:0] waddr = 0;
  integer cycles = 0;
  real ratio = 0.5;
  reg [99:0] wide = 0;
  reg signed [7:0] sval = -8'sd5;
  wire [99:0] wide_inv = ~wide;
  wire forced_w = en & rst;
  reg [15:0] lo_hi;
  always @(*) lo_hi = {a, b};
  reg [15:0] lo_hi_q;
  always @(posedge clk) lo_hi_q <= lo_hi;
  assign comb_and = a & b;
  wire [WIDTH-1:0] a_buf;
  assign a_buf = a;
  // a net driven by a constant (z) assignment, deposited by the test
  // through the input port of a submodule it is connected to
  wire [1:0] undriven;
  wire dep_r;
  assign dep_r = undriven[0];
  wire [3:0] dep_n;
  dep_count u_dep (.clk(clk), .r(dep_r), .n(dep_n));
  adder #(.W(WIDTH)) u_add (.clk(clk), .a(a), .b(b), .s(sum));
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (rst) count <= 0;
    else if (en) count <= count + 1;
    mem[waddr] <= count;
    waddr <= waddr + 1;
    rdata <= mem[4];
  end
  genvar i;
  generate for (i = 0; i < 3; i = i + 1) begin : stage
    reg [7:0] q;
    always @(posedge clk) q <= count + i;
  end endgenerate
endmodule
