// A clocked block assigns the inputs of an always @* without changing them
// for many clock cycles (the always @* never runs, its output stays x), then
// changes one for a moment and later for good. With --jit the code compiled
// for the clock domain and the settle pass after it (in their fast versions
// too, once specialized) must still wake the always @* on those changes.
module t;
  reg clk = 0;
  reg [15:0] s = 16'hace1;
  reg [3:0] g = 5, h = 2;
  reg [7:0] o, a, b;
  reg [10:0] cyc = 0;
  always @(posedge clk) begin
    s <= {s[14:0], s[15] ^ s[13] ^ s[12] ^ s[10]};
    cyc <= cyc + 1;
    g = s[0] ? 4'd5 : 4'd5;
    if (cyc == 1500) begin g = 4'd1; g = 4'd5; end
    if (cyc >= 1700) h <= 4'd3;
  end
  always @* o = g + h;
  always @* a = s[7:0] + 8'd1;
  always @* b = a ^ s[15:8];
  initial begin
    repeat (1800) begin
      #1 clk = 1;
      #1 clk = 0;
      if (cyc == 1400 || cyc == 1600 || cyc == 1800) $display("%0d s=%h o=%0d b=%h", cyc, s, o, b);
    end
    $finish;
  end
endmodule
