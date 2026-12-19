// async reset, two clocks, negedge, memory with byte enables, wide arithmetic
module ram #(parameter AW = 4) (input logic clk, input logic [AW-1:0] a, input logic [3:0] be,
                                input logic [31:0] wd, input logic we, output logic [31:0] rd);
  logic [31:0] mem [1 << AW];
  initial for (int i = 0; i < (1 << AW); i++) mem[i] = 0;
  always_ff @(posedge clk) begin
    if (we) begin
      if (be[0]) mem[a][7:0] <= wd[7:0];
      if (be[1]) mem[a][15:8] <= wd[15:8];
      if (be[2]) mem[a][23:16] <= wd[23:16];
      if (be[3]) mem[a][31:24] <= wd[31:24];
    end
    rd <= mem[a];
  end
endmodule

module t;
  logic clk = 0, clk2 = 0, rst_n = 0;
  logic [3:0] a = 0, be = 0;
  logic [31:0] wd = 0, rd;
  logic we = 0;
  logic [7:0] cnt, cnt2, ncnt;
  logic [127:0] wide, wsum;
  logic [63:0] prod;
  logic signed [95:0] sw;
  ram r (.clk(clk), .a(a), .be(be), .wd(wd), .we(we), .rd(rd));
  always #5 clk = ~clk;
  always #7 clk2 = ~clk2;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) cnt <= 0; else cnt <= cnt + 1;
  always_ff @(posedge clk2 or negedge rst_n)
    if (!rst_n) cnt2 <= 8'd100; else cnt2 <= cnt2 - 1;
  always_ff @(negedge clk or negedge rst_n)
    if (!rst_n) ncnt <= 0; else ncnt <= ncnt + 2;
  always_comb begin
    wide = {cnt, 120'h0} | {64'h0, cnt2, 56'h0} | 128'(cnt) * 128'h1_0000_0001_0000_0001;
    wsum = wide + {wide[63:0], wide[127:64]} - (wide >> 7);
    prod = 64'(cnt) * 64'(cnt2) * 64'h1_0000_0001;
    sw = 96'sd0 - 96'(cnt) * 96'sh1_0000_0000_0000;
  end
  always @(posedge clk) if (rst_n && cnt[2:0] == 0)
    $display("t=%0t cnt=%0d cnt2=%0d ncnt=%0d rd=%h wide=%h wsum=%h prod=%h sw=%0d lt=%0d",
             $time, cnt, cnt2, ncnt, rd, wide, wsum, prod, sw, sw < -96'sd5);
  initial begin
    #12 rst_n = 1;
    repeat (16) begin
      @(negedge clk);
      we = 1; a = a + 1; be = {be[2:0], ~be[3]}; wd = {wd[23:0], 8'(a * 17)};
    end
    we = 0;
    repeat (16) begin @(negedge clk); a = a - 1; end
    #3 rst_n = 0;
    #20 rst_n = 1;
    #100 $finish;
  end
endmodule
