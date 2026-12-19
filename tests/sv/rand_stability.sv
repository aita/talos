// per-process random number generators and random stability
// (IEEE 1800-2017 18.14): every process has its own generator, seeded from
// its parent when it is created; objects of classes with random properties
// get their own generator, seeded from the creating process. Checked against
// the LRM (iverilog and Verilator 5.020 share one generator between processes).
class Pkt;
  rand bit [15:0] a;
  rand bit [7:0] b;
  constraint c { b < 100; }
endclass
class Plain;
  int x;
endclass
module m;
  int first;
  initial first = $urandom;
endmodule
module t;
  m u1(), u2();
  int va[4], vb[4], wa[4], wb[4];
  int s1, s2;
  initial begin
    process p;
    string st;
    int x, y, ok;
    Pkt k1, k2;
    Plain pl;
    p = process::self();
    // children are seeded from the parent in creation order: their sequences
    // do not depend on how they interleave or on what the siblings do
    st = p.get_randstate();
    fork
      begin for (int i = 0; i < 4; i++) begin #1 va[i] = $urandom; end end
      begin for (int i = 0; i < 4; i++) vb[i] = $urandom; end
    join
    p.set_randstate(st);
    fork
      begin for (int i = 0; i < 4; i++) wa[i] = $urandom; end
      begin #1; wb[0] = $urandom; for (int i = 1; i < 4; i++) wb[i] = $urandom_range(9); end
      begin repeat (10) x = $urandom; end
    join
    ok = 1;
    foreach (va[i]) if (va[i] != wa[i]) ok = 0;
    $display("fork: a same=%0d b first same=%0d", ok, vb[0] == wb[0]);
    $display("fork: a/b differ=%0d", va[0] != vb[0]);
    // an object's generator is seeded at new() from the creating process:
    // randomize() does not touch the process's generator
    p.set_randstate(st);
    k1 = new;
    x = $urandom;
    void'(k1.randomize());
    s1 = {k1.a, k1.b};
    p.set_randstate(st);
    k2 = new;
    repeat (5) void'(k2.randomize());
    y = $urandom;
    k2 = new;
    p.set_randstate(st);
    k2 = new;
    void'(k2.randomize());
    $display("obj: same=%0d proc same=%0d", s1 == {k2.a, k2.b}, x == y);
    // objects without random properties do not draw from the process
    p.set_randstate(st);
    x = $urandom;
    p.set_randstate(st);
    pl = new;
    $display("plain: same=%0d", x == $urandom);
    // srandom() of an object and of a process
    k1.srandom(42); k2.srandom(42);
    void'(k1.randomize()); void'(k2.randomize());
    ok = k1.a == k2.a && k1.b == k2.b;
    void'(k1.randomize());
    $display("srandom obj: same=%0d next differs=%0d", ok, k1.a != k2.a || k1.b != k2.b);
    p.srandom(7);
    x = $urandom;
    p.srandom(7);
    $display("srandom proc: same=%0d", x == $urandom);
    // the generator of another process
    fork
      begin
        process q[2];
        int r[2];
        fork
          begin q[0] = process::self(); #1 r[0] = $urandom; end
          begin q[1] = process::self(); #1 r[1] = $urandom; end
        join_none
        #0;
        q[0].srandom(99);
        q[1].srandom(99);
        wait fork;
        $display("srandom other: same=%0d", r[0] == r[1]);
        q[0].set_randstate(q[1].get_randstate());
      end
    join
    // std::randomize() uses the process's generator
    p.set_randstate(st);
    ok = std::randomize(x, y) with { x inside {[0:1000]}; y > x; };
    s2 = x;
    p.set_randstate(st);
    ok = std::randomize(x, y) with { x inside {[0:1000]}; y > x; };
    $display("std::randomize same=%0d", s2 == x);
    // static processes have their own generators: instances differ
    $display("instances differ=%0d", u1.first != u2.first);
  end
  // a static process with its own sequence, independent of the others
  int c[3];
  initial begin
    #5;
    foreach (c[i]) c[i] = $urandom_range(1000);
    $display("second initial: %0d %0d %0d", c[0], c[1], c[2]);
  end
endmodule
