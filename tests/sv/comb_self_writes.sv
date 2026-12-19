// Combinational processes that write variables they also read (loop
// variables, intermediates, feedback) must not wake themselves: an always
// block is not waiting on its event control while its body runs, and
// always_comb excludes variables written in the block from its implicit
// sensitivity (IEEE 1800 9.2.2.2).
module t;
  logic [1:0] w1;
  // regression: this never finished in the interpreter
  always_comb begin
    w1 = 0;
    for (int k = 0; k < 2; k++) w1 = w1 ^ (2'h0 << k);
  end

  // always_comb whose only reads are its own writes: runs once at time 0
  logic [3:0] c1, c2;
  always_comb begin
    c1 = 4'd5;
    for (int k = 0; k < 3; k++) c1 = c1 + k[3:0];
    c2 = c1 ^ 4'hf;
  end

  logic [7:0] a, b;
  logic [7:0] y1, y2, y3, y4, y5, tmp;
  logic [7:0] cnt = 0;
  integer i;

  function automatic logic [7:0] f(input logic [7:0] x);
    logic [7:0] r;
    r = 0;
    for (int j = 0; j < 4; j++) r = r + (x >> j);
    return r;
  endfunction

  task automatic tk(input logic [7:0] x, output logic [7:0] o);
    logic [7:0] acc;
    acc = x;
    for (int q = 0; q < 3; q++) acc = acc ^ (x << q);
    o = acc;
  endtask

  // always @* reading a module-level loop variable and an intermediate
  always @* begin
    tmp = a ^ b;
    y1 = 0;
    for (i = 0; i < 4; i = i + 1) y1 = y1 + (tmp >> i);
  end

  // always_comb with a block-local loop variable, a function and a task
  always_comb begin
    y2 = f(a);
    for (int k = 0; k < 3; k++) y2 = y2 ^ (b << k);
    tk(y2, y3);
  end

  // feedback through a variable in its own event control: one evaluation
  // per change of a2 (the block is not waiting while it writes cnt)
  logic [7:0] a2 = 0;
  always @(a2 or cnt) cnt = cnt + 1;

  // a while loop over a named-block variable
  always @* begin : blk
    int n;
    n = 0;
    y4 = a;
    while (n < 3) begin
      y4 = y4 + n[7:0];
      n = n + 1;
    end
  end

  // array intermediate written in a loop, then read
  logic [7:0] arr [0:3];
  always_comb begin
    for (int k = 0; k < 4; k++) arr[k] = a + k[7:0];
    y5 = arr[0] ^ arr[b[1:0]];
  end

  logic [3:0] l;
  always_latch begin
    if (a[0]) begin
      l = 0;
      for (int k = 0; k < 2; k++) l = l + b[3:0];
    end
  end

  initial begin
    a = 8'h13; b = 8'h34;
    #1 $display("%0t w1=%b c1=%0d c2=%0d y1=%0d y2=%0d y3=%0d y4=%0d y5=%0d l=%0d cnt=%0d", $time, w1, c1, c2, y1, y2, y3, y4, y5, l, cnt);
    a = 8'h81; a2 = 1;
    #1 $display("%0t w1=%b c1=%0d c2=%0d y1=%0d y2=%0d y3=%0d y4=%0d y5=%0d l=%0d cnt=%0d", $time, w1, c1, c2, y1, y2, y3, y4, y5, l, cnt);
    b = 8'hfe; a2 = 2;
    #1 $display("%0t w1=%b c1=%0d c2=%0d y1=%0d y2=%0d y3=%0d y4=%0d y5=%0d l=%0d cnt=%0d", $time, w1, c1, c2, y1, y2, y3, y4, y5, l, cnt);
    a = 8'h07; b = 8'h03; a2 = 2;
    #1 $display("%0t w1=%b c1=%0d c2=%0d y1=%0d y2=%0d y3=%0d y4=%0d y5=%0d l=%0d cnt=%0d", $time, w1, c1, c2, y1, y2, y3, y4, y5, l, cnt);
    $finish;
  end
endmodule
