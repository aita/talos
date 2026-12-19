// A clock domain crossing checked with multiply-clocked assertions
// (IEEE 1800-2017 16.13). The source clock clk_s rises at 5, 15, 25, ...;
// the destination clock clk_d at 8, 24, 40, 56, 72, 88, 104, 120, 136, 152,
// 168, 184, 200.
//
// A request (req, with data) crosses into clk_d through a two-flop
// synchronizer; ack is the synchronized request. The first request (req
// high from 12 to 60) reaches ack at 40 (sampled at 56); the second one
// (high from 110 to 118) is too short for clk_d and is lost.
module t;
  logic clk_s = 0, clk_d = 0;
  always #5 clk_s = ~clk_s;
  initial begin #8 clk_d = 1; forever #8 clk_d = ~clk_d; end
  logic req = 0, sync1 = 0, sync2 = 0, x = 0, y = 0;
  logic [7:0] data = 0, dout = 0;
  wire ack = sync2;
  always @(posedge clk_d) begin
    sync1 <= req;
    sync2 <= sync1;
    if (sync1 && !sync2) dout <= data;
  end
  initial begin
    #12 req = 1; data = 8'ha5;
    #48 req = 0;
    #50 req = 1; data = 8'h3c;
    #8 req = 0;
  end
  initial begin #142 x = 1; #6 x = 0; end
  initial #205 $finish;

  // the request is acknowledged within 1 to 3 destination clocks after the
  // first destination clock that follows it (15 -> 24, ack at 40..72:
  // passes at 56; 115 -> 120, ack at 136..168: fails at 168)
  a_ack: assert property (@(posedge clk_s) $rose(req) |=> @(posedge clk_d) ##[1:3] ack)
    $display("%0t a_ack pass", $time);
    else $display("%0t a_ack fail", $time);

  // the data captured in the destination domain is the one sent (a local
  // variable carries it across the clocks)
  property p_data;
    logic [7:0] v;
    @(posedge clk_s) ($rose(req), v = data) |=> @(posedge clk_d) ##[1:3] (dout == v);
  endproperty
  a_data: assert property (p_data) $display("%0t a_data pass", $time);
    else $display("%0t a_data fail", $time);

  // the rise of ack ($rose with the destination clock), seen in the
  // source domain with .matched at the next clk_s tick (56 -> 65)
  sequence s_ack;
    @(posedge clk_d) $rose(ack);
  endsequence
  c_ack: cover property (@(posedge clk_s) s_ack.matched) $display("%0t c_ack", $time);

  // two leading clocks and no clock from the context: an attempt starts at
  // every tick of either clock, and each operand is checked at the first
  // tick of its clock at or after the start (x is 1 at clk_s 145: the
  // attempts started at 136 and 145 fail at 145)
  a_both: assert property ((@(posedge clk_s) !x) and (@(posedge clk_d) !y))
    else $display("%0t a_both fail", $time);

  initial $assertvacuousoff;
endmodule
