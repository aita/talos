module dut (input logic clk, rst, input logic [7:0] d, output logic [7:0] q, output logic par);
  always_ff @(posedge clk) if (rst) q <= '0; else q <= q + d;
  assign par = ^q;
endmodule

module t;
  logic clk = 0, rst = 1;
  logic [7:0] d, q;
  logic par;
  integer fd, i;
  logic [7:0] mem [0:7];
  dut u (.*);
  always #5 clk = ~clk;
  initial begin
    $dumpfile("talos_tb_misc.vcd");
    $dumpvars(0, t);
    for (i = 0; i < 8; i = i + 1) mem[i] = 8'(i * 3 + 1);
    d = 0;
    @(posedge clk); #1 rst = 0;
    for (i = 0; i < 8; i++) begin
      d = mem[i];
      @(posedge clk); #1;
      $display("%0t q=%0d par=%b", $time, q, par);
    end
    fd = $fopen("/dev/null", "w");
    $fdisplay(fd, "q=%h", q);
    $fclose(fd);
    $strobe("strobe q=%0d", q);
    #1 $display("u.q=%0d", u.q);
    $finish;
  end
endmodule
