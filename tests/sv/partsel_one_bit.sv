// a part-select wider than a variable of range [0:0]: x beyond its bit
module top;
  reg [0:0] v = 1;
  reg [7:0] mem [0:7];
  reg [2:0] r;
  initial begin
    r = v[2:0];
    $display("%b %b", v[2:0], r);
    mem[1] = 5;
    $display("%b", mem[v[2:0]]);
    v[2:0] = 3'b110;
    $display("%b", v);
  end
endmodule
