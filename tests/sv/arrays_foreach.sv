module t;
  int a [4];
  logic [7:0] m [2][3];
  int sum;
  initial begin
    foreach (a[i]) a[i] = i * i;
    foreach (m[i, j]) m[i][j] = 8'(i * 10 + j);
    sum = 0;
    foreach (a[i]) sum += a[i];
    $display("sum=%0d", sum);
    foreach (m[i, j]) $write("%0d ", m[i][j]);
    $display("");
    $display("%0d %0d %0d %0d", $size(a), $size(m, 2), $left(m, 2), $high(a));
    for (int i = 0; i < 10; i++) begin
      if (i == 2) continue;
      if (i == 5) break;
      $write("%0d", i);
    end
    $display("");
    $finish;
  end
endmodule
