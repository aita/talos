// intra-assignment event controls: a <= @(e) b, a <= repeat (n) @(e) b,
// a = repeat (n) @(e) b (IEEE 1800-2017 9.4.5)
module top;
  reg clk = 0;
  reg [7:0] a = 0, b = 0, c = 0, m [0:3];
  integer n = 3, neg = -2, i;
  event ev;
  always #5 clk = ~clk;
  initial begin
    for (i = 0; i < 4; i = i + 1) m[i] = 0;
    b = 8'h11;
    a <= @(posedge clk) b;        // value and target taken now
    b = 8'h22;
    c <= repeat (n) @(posedge clk) 8'h33;
    i = 1;
    m[i] <= repeat (2) @(negedge clk) b;
    i = 2;
    #1 $display("%0t a=%h c=%h m=%h %h %h", $time, a, c, m[0], m[1], m[2]);
    @(posedge clk) #1 $display("%0t a=%h c=%h m=%h %h %h", $time, a, c, m[0], m[1], m[2]);
    @(posedge clk) #1 $display("%0t a=%h c=%h m=%h %h %h", $time, a, c, m[0], m[1], m[2]);
    @(posedge clk) #1 $display("%0t a=%h c=%h m=%h %h %h", $time, a, c, m[0], m[1], m[2]);
    // a count <= 0 updates at once (in the NBA region)
    a <= repeat (neg) @(posedge clk) 8'h44;
    #0 $display("%0t a=%h", $time, a);
    #1 $display("%0t a=%h", $time, a);
    // blocking form: the process waits; the value is the one before the wait
    b = 8'h55;
    fork
      #12 b = 8'h66;
    join_none
    a = repeat (2) @(posedge clk) b;
    $display("%0t a=%h b=%h", $time, a, b);
    // several pending updates of one target
    a <= repeat (1) @ev 8'h01;
    a <= repeat (2) @ev 8'h02;
    #1 -> ev;
    #1 $display("%0t a=%h", $time, a);
    -> ev;
    #1 $display("%0t a=%h", $time, a);
    $finish;
  end
endmodule
