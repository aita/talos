// a generate block names a clocking block of the module, declared before or
// after it
module t;
  bit k;
  logic [3:0] v = 5, w;
  clocking cb @(posedge k); input v; output w; endclocking
  if (1) begin : g
    always @(cb) $display("%0t cb.v=%b", $time, cb.v);
    cp: cover property (@(cb) v == 2) $display("%0t v is 2", $time);
    initial begin @(cb) cb.w <= 9; #1 $display("%0t w=%0d", $time, w); end
  end
  initial begin
    #1 k = 1; v = 2;
    repeat (4) #1 k = !k;
  end
endmodule
