// Randomization of a rand array of object handles, constraints on their
// properties from the container, function calls and unique in constraints,
// dist in an inline constraint.
module top;
  class Item;
    rand bit [7:0] v;
    constraint c { v < 10; }
  endclass
  class Holder;
    rand Item items[];
    rand bit [7:0] x, y;
    rand bit [7:0] u[];
    constraint ci { foreach (items[i]) items[i].v > i + 5; }
    constraint cy { y == dbl(x); x < 100; }
    constraint cu { u.size() == 5; unique {u}; foreach (u[i]) u[i] < 5; }
    function bit [7:0] dbl(bit [7:0] a); return a * 2; endfunction
    function new(); items = new[3]; foreach (items[i]) items[i] = new; endfunction
  endclass
  initial begin
    Holder h = new;
    int r, bad, small, chk;
    for (int i = 0; i < 200; i++) begin
      r = h.randomize() with { x dist {[0:9] :/ 1, [10:99] :/ 1}; };
      if (r != 1 || h.y != h.x * 2 || h.x >= 100) bad++;
      if (h.x < 10) small++;
      foreach (h.items[k]) if (h.items[k].v >= 10 || h.items[k].v <= k + 5) bad++;
      if (h.u.size() != 5) bad++;
      foreach (h.u[a]) foreach (h.u[b]) if (a != b && h.u[a] == h.u[b]) bad++;
      chk = chk * 3 + h.x + h.items[2].v;
    end
    $display("bad=%0d dist_ok=%0d", bad, small > 70 && small < 130);
    $display("checksum=%0d", chk);
    $finish;
  end
endmodule
