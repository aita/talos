// weak_reference (IEEE 1800-2023 8.30): does not keep its object alive
module t;
  class N;
    int v; int pad[];
    function new(int v); this.v = v; pad = new[1000]; endfunction
  endclass
  class D extends N; function new(); super.new(50); endfunction endclass
  class Cache;
    std::weak_reference #(N) w[int];
  endclass
  N strong, o;
  D d = new;
  weak_reference #(N) w, w0, wd, wn;
  Cache c = new;
  int live;
  longint id;
  initial begin
    strong = new(4);
    w = new(strong);
    begin
      automatic N tmp = new(5);
      w0 = new(tmp);
      $display("%0d", w0.get().v);
      tmp = null;
    end
    wd = new(d);
    wn = new(null);
    $display("%b", wn.get() == null);
    for (int i = 0; i < 100; i++) begin
      o = new(i);
      c.w[i] = new(o);
      #1;
    end
    // garbage, until the unreferenced objects are collected
    repeat (200000) begin o = new(0); if (w0.get() == null) break; #1; end
    $display("collected %b", w0.get() == null);
    foreach (c.w[i]) live += c.w[i].get() != null;
    $display("live < 100: %b", live < 100);
    $display("%0d %0d", w.get().v, wd.get().v);
    $display("%b", w.get() == strong);
    id = weak_reference#(N)::get_id(strong);
    $display("%b %b", id == weak_reference#(N)::get_id(w.get()), id == weak_reference#(N)::get_id(d));
    $display("%0d", weak_reference#(N)::get_id(null));
    w.clear();
    $display("%b", w.get() == null);
  end
endmodule
