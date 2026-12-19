// Automatic variables declared in blocks of static processes and of class
// methods: each entry into the block creates a new instance, and threads
// forked in that activation keep referring to it (IEEE 1800-2017 6.21, 9.3.2)
class C;
  int base = 100;
  task run();
    for (int i = 0; i < 3; i++) begin
      int j = base + i;  // automatic: a class method is automatic
      fork
        #1 $display("C j=%0d", j);
      join_none
    end
  endtask
endclass

module t;
  C c;
  int n = 0;
  function automatic void f(int n);
    for (int i = 0; i < n; i++) begin
      automatic int j = i * 3;
      fork #1 $display("f j=%0d", j); join_none
    end
  endfunction
  task automatic rec(int d);
    for (int i = 0; i < 2; i++) begin
      automatic int r = d * 10 + i;
      fork #1 $display("rec r=%0d", r); join_none
      if (d > 0) rec(d - 1);
      #0;
    end
  endtask
  task automatic qt();
    for (int i = 0; i < 3; i++) begin
      automatic int q[$] = {i};
      fork begin #1 q.push_back(i + 10); $display("q=%p", q); end join_none
      q.push_back(99);
    end
  endtask
  task automatic nf();
    for (int i = 0; i < 2; i++) begin
      automatic int a = i;
      fork
        begin
          for (int k = 0; k < 2; k++) begin
            automatic int b = a * 10 + k;
            fork #1 $display("nf a=%0d b=%0d", a, b); join_none
          end
        end
      join_none
    end
  endtask
  class K;
    task m();
      for (int i = 0; i < 2; i++) begin
        int z;
        fork #1 $display("K z=%0d", z); join_none
        z = z + i + 1;
      end
    endtask
  endclass
  function automatic int fz();
    int s = 0;
    for (int i = 0; i < 3; i++) begin
      int z;  // automatic: reset to 0 on each entry
      z = z + i + 1;
      s += z;
    end
    return s;
  endfunction
  reg go = 0;
  always @(posedge go)
    for (int i = 0; i < 2; i++) begin
      automatic int a2 = i + 40;
      fork #1 $display("always a=%0d", a2); join_none
    end
  // static task: explicitly automatic block variables
  task static st(int n);
    for (int i = 0; i < n; i++) begin
      automatic int s = i * 7;
      fork #3 $display("st s=%0d", s); join_none
    end
  endtask

  initial begin
    K k;
    // the idiom
    for (int i = 0; i < 3; i++) begin
      automatic int j = i;
      fork
        begin #1 $display("j=%0d i=%0d", j, i); end
      join_none
    end
    // a static block variable: one instance
    for (int i = 0; i < 3; i++) begin
      int k;
      k = i * 10;
      fork #2 $display("k=%0d", k); join_none
    end
    #5;
    c = new;
    c.run();
    #5;
    // nested blocks: an inner instance per inner entry, the outer one shared
    for (int a = 0; a < 2; a++) begin
      automatic int x = a;
      for (int b = 0; b < 2; b++) begin
        automatic int y = 10 * x + b;
        fork #1 $display("nested x=%0d y=%0d", x, y); join_none
      end
      x = x + 100;  // after the forks, in the same activation: seen by them
    end
    #5;
    // written by the parent after the fork, before the child reads it
    for (int i = 0; i < 2; i++) begin
      automatic int w = i;
      fork begin #1 $display("w=%0d", w); w = w + 1000; end join_none
      w = w + 50;
      #2 $display("parent w=%0d", w);
    end
    #5;
    // a variable without initializer is reset at each entry
    for (int i = 0; i < 2; i++) begin
      automatic int z;
      fork #1 $display("z=%0d", z); join_none
      z = z + i + 1;
    end
    #5;
    st(2);
    #5;
    // a block local of a fork branch: one instance per branch activation
    for (int i = 0; i < 3; i++)
      fork
        begin
          automatic int q;
          q = n;
          n = n + 1;
          #1 $display("q=%0d", q);
        end
      join_none
    #5;
    // a function forking in a loop (the threads start when it returns)
    f(3);
    #2;
    // recursion
    rec(1);
    #3;
    // a queue: each instance has its own; the loop variable is shared
    qt();
    #3;
    // nested forks
    nf();
    #3;
    // a class task: block variables are implicitly automatic
    k = new;
    k.m();
    #3;
    go = 1;
    #3;
    $display("fz=%0d", fz());
  end
endmodule
