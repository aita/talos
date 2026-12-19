// Constrained randomization: scalar constraints, enums, randc, inheritance,
// inline constraints, rand_mode / constraint_mode, post_randomize, inside
// with arrays. Constraints are checked by the testbench over many calls; the
// checksum lines are deterministic for the default seed.
module top;
  typedef enum {IDLE, READ, WRITE} op_e;
  typedef enum {RED, GREEN, BLUE} color_e;
  class Pkt;
    rand bit [7:0] a, b;
    rand bit [3:0] len;
    rand color_e c;
    randc bit [2:0] rc;
    bit [7:0] fixed;
    constraint c1 { a < b; }
    constraint c2 { len inside {[2:5], 9}; }
    constraint c3 { c != GREEN; }
    constraint c4 { (c == RED) -> a < 10; }
  endclass
  class Tx;
    rand op_e op;
    rand bit [15:0] addr;
    rand bit [7:0] len;
    bit [15:0] base = 16'h1000;
    int allowed[] = '{1, 2, 4, 8};
    static int count;
    constraint c_op { op != IDLE; }
    constraint c_addr { addr >= base; addr < base + 16'h100; addr % 4 == 0; }
    constraint c_len { len inside {allowed}; }
    constraint c_rw { op == WRITE -> len <= 2; }
    constraint c_neg { !(addr inside {[16'h1000:16'h100f]}); }
    function bit ok();
      return op != IDLE && addr >= base && addr < base + 16'h100 && addr % 4 == 0 &&
             (len inside {allowed}) && !(op == WRITE && len > 2) && !(addr inside {[16'h1000:16'h100f]});
    endfunction
    function void post_randomize(); count++; endfunction
  endclass
  class Child extends Tx;
    rand bit [3:0] tag;
    constraint c_tag { tag == addr[5:2]; }
  endclass
  initial begin
    Tx t = new; Child c = new;
    int bad, reads, writes, lens[9];
    bit [15:0] lo = 16'h1080;
    for (int i = 0; i < 300; i++) begin
      if (!t.randomize()) bad++;
      if (!t.ok()) bad++;
      if (t.op == READ) reads++; else writes++;
      lens[t.len]++;
    end
    $display("tx bad=%0d reads_ok=%0d lens_ok=%0d", bad, reads > 90 && reads < 210, lens[1] > 0 && lens[2] > 0 && lens[4] > 0 && lens[8] > 0 && lens[3] == 0);
    for (int i = 0; i < 100; i++) begin
      if (!c.randomize() with { addr >= lo; op == READ; }) bad++;
      if (!c.ok() || c.addr < lo || c.op != READ || c.tag != c.addr[5:2]) bad++;
    end
    $display("child bad=%0d count=%0d", bad, Tx::count);
    // constraint_mode query and toggling
    t.c_neg.constraint_mode(0);
    $display("cmode=%0d %0d", t.c_neg.constraint_mode(), t.c_rw.constraint_mode());
    t.base = 16'h2000;
    for (int i = 0; i < 50; i++) begin
      void'(t.randomize());
      if (t.addr < 16'h2000 || t.addr >= 16'h2100) bad++;
    end
    $display("rebased bad=%0d", bad);
    t.addr.rand_mode(0);
    $display("rmode addr=%0d op=%0d", t.addr.rand_mode(), t.op.rand_mode());
    begin
      Pkt p = new;
      int ok, nred, sum, seen[8];
      bad = 0;
      for (int i = 0; i < 400; i++) begin
        ok = p.randomize();
        if (!ok) bad++;
        if (!(p.a < p.b)) bad++;
        if (!(p.len inside {[2:5], 9})) bad++;
        if (p.c == GREEN) bad++;
        if (p.c == RED && p.a >= 10) bad++;
        if (p.c == RED) nred++;
        sum += p.a + p.b + p.len;
      end
      // randc: every value once per cycle of 8
      for (int cyc = 0; cyc < 3; cyc++) begin
        for (int k = 0; k < 8; k++) seen[k] = 0;
        for (int i = 0; i < 8; i++) begin
          void'(p.randomize());
          seen[p.rc]++;
        end
        for (int k = 0; k < 8; k++) if (seen[k] != 1) bad++;
      end
      $display("pkt bad=%0d red_share_ok=%0d", bad, nred > 100 && nred < 300);
      $display("pkt checksum nred=%0d sum=%0d", nred, sum);
    end
    $finish;
  end
endmodule
