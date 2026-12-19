module t;
  reg [7:0] r;
  reg a, b;
  reg [3:0] fv;
  reg [7:0] q8;
  wire w;
  wire [7:0] n;
  assign w = a & b;
  assign n = r + 1;
  reg clk = 0;
  reg [3:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;
  initial begin
    $monitor("%0t r=%h w=%b n=%h cnt=%0d", $time, r, w, n, cnt);
    r = 8'h10; a = 1; b = 1;
    #12 force w = 1'b0;
    #1 force r = 8'haa;
    #1 r = 8'h55;
    #1 a = 0;
    #1 release w;
    #1 release r;
    #1 r = 8'h33;
    fv = 4'h5; q8 = 8'hff;
    #1 force n[3:0] = 4'h5;
    #1 a = 1; fv = 4'he;
    #1 release n[3:0];
    #1 force cnt = 4'd9;
    #20 release cnt;
    #11 force r = q8;
    #1 q8 = 8'h12;
    #1 $display("r=%h n=%h", r, n);
    #1 release r;
    #1 $finish;
  end
endmodule
