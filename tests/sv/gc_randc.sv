// garbage collection and randc: a new object that reuses the handle of a
// collected object (handles: generation << 32 | slot) starts its own randc
// cycles (a full permutation)
class R;
  randc bit [2:0] v;
endclass

module top;
  R c, d, other;
  longint hc, hd;
  int seen, reused, perms;
  function automatic int next(R x);
    void'(x.randomize());
    return x.v;
  endfunction
  initial begin
    other = new;
    for (int round = 0; round < 4; round++) begin
      c = new;
      hc = c;
      // leave one value of the cycle unused
      repeat (7) void'(next(c));
      c = null;
      void'(next(other));
      // allocate until a collection has freed c and its slot is reused
      for (int i = 0; i < 200000; i++) begin
        d = new;
        hd = d;
        if (hd[31:0] == hc[31:0]) break;
      end
      reused += hd[31:0] == hc[31:0] && hd != hc;
      seen = 0;
      repeat (8) seen |= 1 << next(d);
      perms += seen == 255;
    end
    $display("handles reused: %0d, first cycles that are permutations: %0d", reused, perms);
  end
endmodule
