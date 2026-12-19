// value changes that do not last: a variable written more than once in one
// process step; each change is reported with the value it changed to
// (IEEE 1800-2017 38.36.1), in compiled and in interpreted code
module glitch;
  logic clk = 0;
  logic s = 0;              // pulses inside one step
  logic [7:0] v = 0;        // vector: whole and a bit watched
  int cnt = 0;              // written in a loop
  logic [7:0] mem [0:3];    // an element written twice
  logic [7:0] f = 0;        // flop: written once per edge (not a glitch)
  logic [7:0] w = 0;        // written twice, ends unchanged

  always @(posedge clk) begin
    s = 1;
    s = 0;
    v = v + 8'd3;
    v = v - 8'd2;
    for (int i = 0; i < 4; i++) cnt = cnt + 1;
    mem[2] = v;
    mem[2] = v + 8'd16;
    w = 8'h55;
    w = 0;
  end
  always_ff @(posedge clk) f <= f + 8'd1;

  initial begin
    for (int i = 0; i < 4; i++) mem[i] = 0;
    $watch_all;
    repeat (2) begin
      #5 clk = 1;
      #5 clk = 0;
    end
    $display("%0t s=%b v=%h cnt=%0d mem2=%h f=%h w=%h", $time, s, v, cnt, mem[2], f, w);
    $finish;
  end
endmodule
