// randcase (18.16): weights evaluated once, zero weights never taken,
// all-zero weights take no branch, distribution follows the weights
module t;
  int cnt[3];
  int calls;
  int x;
  function int w(int v);
    calls++;
    return v;
  endfunction
  initial begin
    for (int i = 0; i < 3000; i++)
      randcase
        1: cnt[0]++;
        2: cnt[1]++;
        0: cnt[2]++;
      endcase
    $display("taken: %0d %0d %0d", cnt[0] > 700 && cnt[0] < 1300, cnt[1] > 1700 && cnt[1] < 2300, cnt[2]);
    x = 5;
    randcase
      w(0): x = 1;
      w(0) + w(0): x = 2;
    endcase
    $display("all zero: x=%0d calls=%0d", x, calls);
    calls = 0;
    randcase
      w(0): x = 1;
      w(3): begin x = 3; randcase 1: x = x * 10; endcase end
    endcase
    $display("nested: x=%0d calls=%0d", x, calls);
    // 64-bit weights
    randcase
      64'h1_0000_0000: x = 7;
      0: x = 8;
    endcase
    $display("wide: x=%0d", x);
  end
endmodule
