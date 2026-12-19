// Many attempts carrying distinct local variable values (the assertion
// runtime drops the states of finished attempts as the simulation runs):
// every attempt latches a counter and checks it three ticks later; the
// counter skips a value whenever it reaches ...999, which fails the three
// attempts that span the skip.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cnt = 0, npass = 0, nfail = 0;
  always @(posedge clk) cnt <= cnt + ((cnt % 1000 == 999) ? 2 : 1);

  property p_lat;
    int x;
    @(posedge clk) (1, x = cnt) |-> ##3 (cnt == x + 3);
  endproperty
  a_lat: assert property (p_lat) npass++; else nfail++;

  initial begin
    #200000;
    $display("pass=%0d fail=%0d", npass, nfail);
    $finish;
  end
endmodule
