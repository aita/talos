interface bus_if (input logic clk);
  logic [7:0] data;
  logic valid;
  modport src (output data, valid, input clk);
  modport dst (input data, valid, clk);
endinterface

module producer (bus_if.src b);
  logic [7:0] n = 0;
  always_ff @(posedge b.clk) begin
    n <= n + 8'd3;
    b.data <= n;
    b.valid <= n[0];
  end
endmodule

module consumer (bus_if.dst b, output logic [15:0] acc);
  initial acc = 0;
  always_ff @(posedge b.clk) if (b.valid) acc <= acc + b.data;
endmodule

module t;
  logic clk = 0;
  logic [15:0] acc;
  bus_if b (clk);
  producer p (b);
  consumer c (b, acc);
  always #5 clk = ~clk;
  initial begin
    b.data = 0; b.valid = 0;
    #1000 $display("acc=%0d", acc);
    $finish;
  end
endmodule
