// Constrained randomization: nested rand objects, enum arrays, queues,
// $countones, if/else, a placement puzzle (8 queens), products, wrap-around
// arithmetic, std::randomize of fixed and dynamic arrays, listed variables,
// srandom, and a larger problem (sorted array with a fixed sum).
module top;
  typedef enum bit [2:0] {A=1, B=2, C=4, D=6} kind_e;
  class Inner;
    rand bit [7:0] v;
    constraint ci { v[0] == 1'b0; v % 3 == 0; }
  endclass
  class Outer;
    rand Inner in1;
    rand kind_e kinds[];
    randc kind_e rk;
    rand bit [15:0] mask;
    rand int q[$];
    rand bit [31:0] addr;
    rand bit mode;
    constraint c0 { kinds.size() == 5; q.size() < 4; q.size() > 0; }
    constraint c1 { foreach (q[i]) q[i] inside {[-3:3]}; }
    constraint c2 { $countones(mask) == 3; }
    constraint c3 { if (mode) addr[1:0] == 0; else { addr < 16; addr > 4; } }
    constraint c4 { in1.v > 100; }
    constraint c5 { foreach (kinds[i]) kinds[i] != C; }
    function new(); in1 = new; endfunction
  endclass
  class Queens;
    rand bit [2:0] col[8];
    constraint cq { foreach (col[i]) foreach (col[j]) if (i < j) {
        col[i] != col[j];
        int'(col[i]) - int'(col[j]) != i - j;
        int'(col[i]) - int'(col[j]) != j - i; } }
  endclass
  class Arith;
    rand bit [7:0] a, b, c;
    rand bit [15:0] p;
    constraint m { a * b == p; a > 3; b > 3; p == 391; }  // 17 * 23
    constraint s { c == (a ^ b); }
  endclass
  class Big;
    rand bit [31:0] x, y, z;
    rand int unsigned arr[];
    rand bit [63:0] wide;
    constraint c1 { x + y + z == 1000000; x > y; y > z; z > 1000; }
    constraint c2 { arr.size() == 64; foreach (arr[i]) { arr[i] < 1000; if (i > 0) arr[i] >= arr[i-1]; } }
    constraint c3 { arr.sum() == 20000; }
    constraint c4 { wide[63:60] == 4'hA; wide % 7 == 3; }
  endclass
  function automatic int lim(int x); return x * 2; endfunction
  initial begin
    Outer o = new; Queens qn = new; Arith ar = new;
    int bad, modes, rkseen[8], ksum;
    bit [7:0] arr[4];
    int dyn[];
    int x;
    for (int i = 0; i < 300; i++) begin
      if (!o.randomize()) bad++;
      if (o.in1.v[0] != 0 || o.in1.v % 3 != 0 || o.in1.v <= 100) bad++;
      if (o.kinds.size() != 5 || o.q.size() < 1 || o.q.size() > 3) bad++;
      foreach (o.kinds[k]) if (!(o.kinds[k] inside {A, B, D})) bad++;
      foreach (o.q[k]) if (o.q[k] < -3 || o.q[k] > 3) bad++;
      if ($countones(o.mask) != 3) bad++;
      if (o.mode && o.addr[1:0] != 0) bad++;
      if (!o.mode && (o.addr >= 16 || o.addr <= 4)) bad++;
      modes += o.mode;
      if (i < 8) rkseen[o.rk]++;
    end
    $display("outer bad=%0d modes_ok=%0d rk=%0d%0d%0d%0d", bad, modes > 100 && modes < 200, rkseen[1], rkseen[2], rkseen[4], rkseen[6]);
    for (int i = 0; i < 20; i++) begin
      if (!qn.randomize()) bad++;
      for (int a = 0; a < 8; a++) for (int b = a + 1; b < 8; b++)
        if (qn.col[a] == qn.col[b] || int'(qn.col[a]) - int'(qn.col[b]) == a - b || int'(qn.col[a]) - int'(qn.col[b]) == b - a) bad++;
    end
    $display("queens bad=%0d", bad);
    if (!ar.randomize()) bad++;
    $display("arith p=%0d c_ok=%0d ab_ok=%0d", 16'(ar.a) * ar.b, ar.c == (ar.a ^ ar.b), (ar.a == 17 && ar.b == 23) || (ar.a == 23 && ar.b == 17));
    for (int i = 0; i < 50; i++) begin
      if (!std::randomize(arr) with { foreach (arr[k]) arr[k] < lim(10); arr[0] == arr[3]; }) bad++;
      foreach (arr[k]) if (arr[k] >= 20) bad++;
      if (arr[0] != arr[3]) bad++;
      if (!std::randomize(dyn) with { dyn.size() == 3; foreach (dyn[k]) dyn[k] inside {[100:105]}; dyn[0] < dyn[1]; }) bad++;
      if (dyn.size() != 3 || dyn[0] >= dyn[1]) bad++;
      foreach (dyn[k]) if (dyn[k] < 100 || dyn[k] > 105) bad++;
    end
    $display("std arrays bad=%0d", bad);
    // listed variables of an object: only mode is randomized
    o.addr = 1232;
    for (int i = 0; i < 10; i++) void'(o.randomize(mode));
    $display("listed addr=%0d mode=%0d", o.addr, o.mode);
    // reproducibility via srandom
    qn.srandom(77);
    void'(qn.randomize());
    x = {qn.col[0], qn.col[1], qn.col[2], qn.col[3], qn.col[4], qn.col[5], qn.col[6], qn.col[7]};
    void'(qn.randomize());
    qn.srandom(77);
    void'(qn.randomize());
    begin
      Big bg = new;
      int s, chk;
      bad = 0;
      for (int i = 0; i < 10; i++) begin
        if (!bg.randomize()) bad++;
        if (bg.x + bg.y + bg.z != 1000000 || !(bg.x > bg.y && bg.y > bg.z && bg.z > 1000)) bad++;
        s = 0;
        foreach (bg.arr[k]) begin s += bg.arr[k]; if (bg.arr[k] >= 1000 || (k > 0 && bg.arr[k] < bg.arr[k-1])) bad++; end
        if (s != 20000) bad++;
        if (bg.wide[63:60] != 4'hA || bg.wide % 7 != 3) bad++;
        chk = chk ^ bg.x ^ bg.arr[10] ^ int'(bg.wide);
      end
      $display("big bad=%0d checksum=%0d", bad, chk);
    end
    $display("srandom same=%0d", x == {qn.col[0], qn.col[1], qn.col[2], qn.col[3], qn.col[4], qn.col[5], qn.col[6], qn.col[7]});
    $finish;
  end
endmodule
