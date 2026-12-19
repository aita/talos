// A local variable passed to a sequence whose .triggered is used (IEEE
// 1800-2017 16.10, 16.13.6): a match of the sequence ending now counts for a
// thread when the sequence holds with the value the thread's variable has
// where .triggered is read, also for a match that started before the
// thread assigned it. Reading such an argument in an expression that a
// thread of the sequence can reach more than once is not supported (the
// assertion is skipped with a note).
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int t = 0;
  always @(negedge clk) t <= t + 1;
  // tick k (time 10k+5): a, b, c, data_in, data_out
  logic [0:9] A = 10'b1000_1000_00;
  logic [0:9] B = 10'b0001_0001_10;
  logic [0:9] C = 10'b0100_0110_00;
  int DI[10] = '{0, 7, 0, 0, 0, 9, 9, 0, 0, 0};
  int DO[10] = '{0, 0, 0, 7, 0, 0, 0, 4, 9, 0};
  wire a = A[t], b = B[t], c = C[t];
  int data_in, data_out;
  assign data_in = DI[t], data_out = DO[t];
  sequence sub_seq2(lv);
    @(posedge clk) a ##1 !a[*0:$] ##1 b && (data_out == lv);
  endsequence
  sequence seq2;
    int v1;
    @(posedge clk) (c, v1 = data_in) ##2 sub_seq2(v1).triggered;
  endsequence
  c2: cover sequence (seq2) $display("%0t seq2 matched", $time);
  property p2;
    int v1;
    @(posedge clk) (c, v1 = data_in) |-> ##2 sub_seq2(v1).triggered;
  endproperty
  a2: assert property (p2) $display("%0t a2 pass", $time); else $display("%0t a2 fail", $time);
  sequence s_rep(lv);
    @(posedge clk) (data_out == lv)[*2];
  endsequence
  property p_rep;
    int v;
    @(posedge clk) (c, v = data_in) |-> ##2 s_rep(v).triggered;
  endproperty
  a_rep: assert property (p_rep);
  initial begin
    $assertvacuousoff;
    #100 $finish;
  end
endmodule
