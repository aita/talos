// combinational network with functions, loops and generate
module popc #(parameter W = 16) (input logic [W-1:0] x, output logic [$clog2(W+1)-1:0] n);
  always_comb begin
    n = 0;
    for (int i = 0; i < W; i++) n = n + x[i];
  end
endmodule

module t;
  function automatic logic [15:0] mix(logic [15:0] a, logic [15:0] b);
    logic [15:0] r;
    r = (a << 3) ^ (b >> 2) ^ {a[7:0], b[15:8]};
    return r + 16'd1;
  endfunction
  logic [15:0] s [0:8];
  logic [4:0] pc [0:7];
  logic [15:0] seed;
  logic [4:0] maxpc;
  genvar g;
  for (g = 0; g < 8; g++) begin : stage
    assign s[g+1] = mix(s[g], 16'(g * 4099 + 7));
    popc #(16) pcnt (.x(s[g+1]), .n(pc[g]));
  end
  assign s[0] = seed;
  always_comb begin
    maxpc = 0;
    for (int i = 0; i < 8; i++) if (pc[i] > maxpc) maxpc = pc[i];
  end
  initial begin
    for (int k = 0; k < 6; k++) begin
      seed = 16'(k * 12345 + 1);
      #1 $display("%h %h %0d %0d", s[4], s[8], pc[7], maxpc);
    end
  end
endmodule
