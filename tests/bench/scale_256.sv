module unit #(parameter [31:0] SEED=1)(input logic clk, rst, output logic [31:0] y);
  logic [31:0] q;
  always_ff @(posedge clk) if (rst) q <= SEED; else q <= {q[30:0], q[31] ^ q[21] ^ q[1] ^ q[0]};
  assign y = (q ^ (q >> 3)) + {q[15:0], q[31:16]};
endmodule
module t;
  localparam N = 256; localparam CYC = 100000;
  logic clk = 0, rst = 1; logic [31:0] acc; logic [31:0] ys [N]; logic [31:0] chain [N+1];
  genvar g;
  generate for (g = 0; g < N; g++) begin : u
    unit #(.SEED(g * 7919 + 1)) i (.clk(clk), .rst(rst), .y(ys[g]));
    assign chain[g+1] = chain[g] ^ ys[g];
  end endgenerate
  assign chain[0] = 0;
  always_ff @(posedge clk) if (rst) acc <= 0; else acc <= acc + chain[N];
  always #1 clk = ~clk;
  initial begin #4 rst = 0; #(2*CYC) $display("acc=%h", acc); $finish; end
endmodule
