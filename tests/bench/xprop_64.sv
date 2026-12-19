// x/z propagation benchmark: x and z values persist for the whole run
// (registers never reset, uninitialised memory words, a tri-stated bus)
module xunit #(parameter [31:0] SEED=1)(input logic clk, rst, output logic [31:0] y, output logic [7:0] k);
  logic [31:0] q;          // reset: known after the first cycles
  logic [15:0] nr;         // never reset: x forever
  logic [7:0] mem [16];    // only even words are ever written
  logic [3:0] wp;
  wire [7:0] bus;          // driven only when q[0] is set, z otherwise
  assign bus = q[0] ? q[15:8] : 8'bz;
  always_ff @(posedge clk) begin
    if (rst) begin q <= SEED; wp <= 0; end
    else begin
      q <= {q[30:0], q[31] ^ q[21] ^ q[1] ^ q[0]};
      nr <= nr + q[15:0];
      if (q[1]) begin mem[{wp[2:0], 1'b0}] <= q[7:0]; wp <= wp + 1; end
    end
  end
  // y: some bits x (nr), some from memory (x for odd words), some z merged
  assign y = {q[31:16] ^ nr, mem[q[3:0]], bus};
  // k: x only when the selected word or bus is unknown
  always @* begin
    if (q[2]) k = mem[q[7:4]] & 8'h0f;
    else k = (bus === 8'bz) ? 8'h55 : bus;
  end
endmodule
module t;
  localparam N = 64; localparam CYC = 50000;
  logic clk = 0, rst = 1;
  logic [31:0] ys [N]; logic [7:0] ks [N];
  logic [31:0] chain [N+1];
  logic [31:0] nx, nz, acc;
  genvar g;
  generate for (g = 0; g < N; g++) begin : u
    xunit #(.SEED(g * 7919 + 1)) i (.clk(clk), .rst(rst), .y(ys[g]), .k(ks[g]));
    assign chain[g+1] = chain[g] ^ ys[g] ^ {24'h0, ks[g]};
  end endgenerate
  assign chain[0] = 0;
  // count unknown results: x/z must keep flowing for the counts to match
  always_ff @(posedge clk) begin
    if (rst) begin nx <= 0; nz <= 0; acc <= 0; end
    else begin
      if ($isunknown(chain[N])) nx <= nx + 1;
      if (^ks[3] === 1'bx) nz <= nz + 1;
      acc <= acc + (chain[N] & 32'h00ff00ff);
    end
  end
  always #1 clk = ~clk;
  initial begin #4 rst = 0; #(2*CYC) $display("nx=%0d nz=%0d acc=%h ys0=%h", nx, nz, acc, ys[0]); $finish; end
endmodule
