// Local variables in properties (IEEE 1800-2017 16.10): a pipeline check
// where each request's tag is carried to its acknowledge, with overlapping
// requests (each attempt has its own copy of the local variable).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): element k
  logic [0:15] REQ = 16'b0110_0010_0000_0000;
  logic [0:15] ACK = 16'b0001_1000_1000_0000;
  int ID[16] = '{0, 10, 11, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0};
  int AID[16] = '{0, 0, 0, 11, 10, 0, 0, 0, 99, 0, 0, 0, 0, 0, 0, 0};
  wire req = REQ[i];
  wire ack = ACK[i];
  int id, ack_id;
  assign id = ID[i];
  assign ack_id = AID[i];

  property p_tag;
    int tag;
    @(posedge clk) (req, tag = id) |-> ##[1:5] (ack && ack_id == tag);
  endproperty
  a_tag: assert property (p_tag) $display("%0t a_tag pass", $time);
    else $display("%0t a_tag fail", $time);

  // a sequence with a local variable and its own clock
  sequence s_echo;
    int x;
    @(posedge clk) (req, x = id) ##[2:3] (ack_id == x);
  endsequence
  a_echo: assert property (req |-> s_echo) $display("%0t a_echo pass", $time);
    else $display("%0t a_echo fail", $time);

  // a declaration assignment initializes the local variable at the start
  // of each evaluation
  property p_init;
    int base = id + 1;
    @(posedge clk) req |=> (ack_id == base - 1 || ack_id == 0);
  endproperty
  a_init: assert property (p_init) $display("%0t a_init pass", $time);
    else $display("%0t a_init fail", $time);

  initial begin
    $assertvacuousoff;
    #160 $finish;
  end
endmodule
