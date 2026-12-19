// loops in compiled processes: for with a variable bound, while,
// do-while, repeat, break and continue, nested loops
module top;
  reg [7:0] n, i, j, acc, cnt;
  reg [15:0] prod;
  integer k;
  always @(n) begin
    acc = 0;
    for (i = 0; i < n; i = i + 1) begin
      if (i == 3) continue;
      if (i == 7) break;
      acc = acc + i;
    end
    cnt = 0;
    j = n;
    do begin
      cnt = cnt + 1;
      j = j >> 1;
    end while (j != 0);
    prod = 1;
    k = 0;
    while (k < n) begin
      prod = prod * 3;
      k = k + 2;
    end
    repeat (n) prod = prod + 1;
    for (i = 0; i < 3; i = i + 1)
      for (j = 0; j < n; j = j + 1) begin
        if (j > i) break;
        prod = prod + 100;
      end
  end
  initial begin
    #1 n = 1;
    #1 $display("n=%0d acc=%0d cnt=%0d prod=%0d", n, acc, cnt, prod);
    n = 5;
    #1 $display("n=%0d acc=%0d cnt=%0d prod=%0d", n, acc, cnt, prod);
    n = 12;
    #1 $display("n=%0d acc=%0d cnt=%0d prod=%0d", n, acc, cnt, prod);
    n = 200;
    #1 $display("n=%0d acc=%0d cnt=%0d prod=%0d", n, acc, cnt, prod);
    n = 0;
    #1 $display("n=%0d acc=%0d cnt=%0d prod=%0d", n, acc, cnt, prod);
  end
endmodule
