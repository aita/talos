// Concurrent assertions: assert/assume/cover property, labels, action
// blocks, implication, cycle delays, property/sequence declarations with
// arguments, default clocking and disable iff.
//
// Stimulus changes on the falling edge; the assertions sample on the rising
// edge at 5, 15, 25, ... (tick k is at time 10k+5).
module t;
  logic clk = 0, rst = 1;
  logic req = 0, ack = 0, done = 0;
  logic [3:0] cnt = 0;
  always #5 clk = ~clk;

  default clocking cb @(posedge clk); endclocking

  // req/ack handshake: req at tick 1 (ack at 2), req at 4 (ack at 7: late),
  // req at 9 (ack at 11)
  int k = 0;
  always @(negedge clk) begin
    k <= k + 1;
    req <= (k == 0 || k == 3 || k == 8);
    ack <= (k == 1 || k == 6 || k == 10);
    rst <= (k < 0);
    cnt <= cnt + 1;
  end
  initial begin
    #200 $finish;
  end

  sequence s_ack(n);
    ##[1:n] ack;
  endsequence

  property p_handshake(logic r, int unsigned lat = 2);
    r |-> s_ack(lat);
  endproperty

  // fails for the request at tick 4 (no ack within 2 ticks), at tick 6
  a_hs: assert property (p_handshake(req)) else $error("handshake: no ack for the request at %0t", $time - 20);
  // passes with the longer latency
  a_hs3: assert property (p_handshake(.lat(3), .r(req)));
  // unlabeled with the default failure message: req is never followed by
  // another req on the next tick, so this fails 3 times
  assert property (req |=> req);
  // overlapping implication with an explicit clock: counter increments
  a_cnt: assume property (@(posedge clk) disable iff (rst) cnt != 15 |=> cnt == $past(cnt) + 1);
  // cover with a pass action
  c_ack: cover property (req ##[1:3] ack) $display("%0t cover: req then ack", $time);
  // pass action on every success, including vacuous ones
  a_pass: assert property (ack |-> !req) $display("%0t a_pass ok", $time);
  // disabled during reset (tick 0); cnt wraps to 0 again at tick 16
  a_nz: assert property (disable iff (rst) cnt != 0);
  chk #(.V(3)) u3 (.clk, .rst(rst || k > 12), .x(cnt));
  chk #(.V(5)) u5 (.clk, .rst, .x(cnt));
endmodule

// default disable iff in another module; checks that x never equals V
module chk #(parameter V = 0) (input logic clk, rst, input logic [3:0] x);
  default clocking @(posedge clk); endclocking
  default disable iff (rst);
  never_v: assert property (x != V);
endmodule
