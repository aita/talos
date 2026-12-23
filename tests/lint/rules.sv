// talos check --lint: every rule, and the cases next to it that are fine
module sub(input logic [3:0] a, input logic en, output logic [3:0] y);
  assign y = en ? a : 4'd0;
endmodule

module top(input logic clk, input logic rst, input logic [7:0] in, output logic [3:0] out);
  typedef enum logic [1:0] {A, B, C} st_t;
  logic [3:0] n, m, k, l1, l2, l3, l4, l5, l6, l7, s1, s2;
  logic [3:0] r1, r2, r3, r4, r5;
  logic [7:0] w8;
  logic never_used;
  logic used_by_port;
  wire  floating;
  logic const0 = 0;
  logic [3:0] mem [0:3];
  st_t st;

  // implicit-net
  assign typo = in[0];
  // port-unconnected, width of a port; `.en()` is left open on purpose
  sub u0(.a(n), .y(m));
  sub u1(.a(in), .en(rst), .y(k));
  sub u2(.a(n), .en(), .y());
  sub u3(.a(4'd1), .en(used_by_port), .y());
  assign used_by_port = 1;

  // width
  always_ff @(posedge clk) begin
    n <= in;
    n <= n + 1;
    n <= 20;
    n <= -1;
    n <= {2'b0, n};
    n <= in[3:0] | 4'h1;
    n <= in >> 4;
    n <= in & 8'h0f;
    w8 <= n * n;
  end

  // latch
  always_comb if (rst) l1 = 1;
  always_comb begin l2 = 0; if (rst) l2 = 1; end
  always_comb case (in[1:0]) 0: l3 = 1; 1: l3 = 2; 2: l3 = 3; endcase
  always_comb case (in[1:0]) 0, 1: l4 = 1; 2, 3: l4 = 2; endcase
  always_comb case (st) A: l5 = 1; B: l5 = 2; C: l5 = 3; endcase
  always_comb unique case (in[2:0]) 0: l6 = 1; 1: l6 = 2; endcase
  always @* casez (in[1:0]) 2'b1?: l7 = 1; 2'b0?: l7 = 2; endcase
  logic held;
  always_latch if (rst) held = in[0];

  // sensitivity
  always @(rst) s1 = {3'b0, rst & in[0]};
  always @(rst or in) s2 = {3'b0, rst & in[0]};

  // blocking-race: r1 is read below, r2 only here
  always_ff @(posedge clk) begin
    r1 = in[3:0];
    r2 = in[7:4];
    r3 <= r2;
  end
  always_ff @(posedge clk) r4 <= r1;
  // nonblocking-comb
  always_comb r5 <= r4;

  // undriven
  assign out = floating ? r3 : {3'b0, const0};
  // unwritten array, and a rule turned off for a line
  logic [3:0] rd;
  assign rd = mem[in[1:0]];
  logic [1:0] quiet;
  assign quiet = in; // talos lint_off width
  // talos lint_off
  assign quiet2 = in;
  assign st = A;
endmodule
