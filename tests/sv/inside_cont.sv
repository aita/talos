module top;
  int allowed[] = '{1, 2, 4, 8};
  int fa[4] = '{1, 2, 4, 8};
  int q[$] = {1, 2, 4, 8};
  bit [7:0] len;
  initial begin
    for (int i = 0; i < 10; i++) begin len = i; $display("%0d %0d %0d %0d", i, len inside {allowed}, len inside {fa}, len inside {q, 9}); end
    $finish;
  end
endmodule
