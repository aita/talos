// A select outside an inner packed dimension or a struct member reads x
// and a write to it is ignored, even when the flattened position lies
// inside the vector (IEEE 1800-2017 11.5.1)
module top;
  typedef struct packed {
    logic [3:0] a;
    logic [3:0] b;
  } ps_t;
  logic [1:0][3:0] m, w, wc, wf;
  logic [2:0][1:0][1:0] c;
  ps_t s;
  int i;
  logic clk = 0;
  logic [1:0][3:0] nb;

  // compiled processes
  always_comb begin
    wc = '0;
    wc[0][4] = 1'b1;
    wc[1][-1] = 1'b1;
    wc[1][2] = 1'b1;
  end
  always @(posedge clk) begin
    wf[0][i] <= 1'b1;
    wf[1][i - 6] <= 1'b1;
  end

  initial begin
    m = 8'b0001_0000;
    $display("%b %b %b %b", m[0][4], m[1][-1], m[1][0], m[0][3]);
    w = '0;
    w[0][5] = 1'b1;
    w[1][-1] = 1'b1;
    w[1][3] = 1'b1;
    i = 4;
    w[0][i] = 1'b1;
    i = -1;
    w[1][i] = 1'b1;
    $display("w=%b", w);
    c = '0;
    c[0][2] = 2'b11;
    c[2][0] = 2'b01;
    c[1][1][2] = 1'b1;
    $display("c=%b", c);
    s = 8'hAB;
    s.b[4] = 1'b0;
    s.a[-1] = 1'b0;
    $display("s=%h %b %b", s, s.b[4], s.a[-1]);
    nb = '0;
    nb[0][4] <= 1'b1;
    #1 $display("nb=%b wc=%b", nb, wc);
    wf = '0;
    i = 4;
    #1 clk = 1;
    #1 $display("wf=%b", wf);
    i = 2;
    clk = 0;
    #1 clk = 1;
    #1 $display("wf=%b", wf);
  end
endmodule
