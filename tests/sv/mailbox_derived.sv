// classes derived from the built-in mailbox and semaphore classes, and
// containers, structs and class handles as mailbox messages (IEEE 1800-2017
// 15.4, 15.3)
module top;
  class Item; int v; function new(int x); v = x; endfunction endclass
  typedef int iq_t[$];
  typedef string sa_t[int];
  typedef struct { int a; int q[$]; } s_t;

  class counting_mb extends mailbox #(int);
    int puts, gets;
    function new(int bound = 0);
      super.new(bound);
    endfunction
    task put(int x);
      puts++;
      super.put(x * 10);
    endtask
    task get(ref int x);
      gets++;
      super.get(x);
    endtask
  endclass

  class plain_mb extends mailbox #(Item);
  endclass

  class mysem extends semaphore;
    int waits;
    function new(int keys = 0);
      super.new(keys);
    endfunction
    task get(int n = 1);
      waits++;
      super.get(n);
    endtask
  endclass

  counting_mb cm;
  mailbox #(int) base;
  plain_mb pm;
  mysem sem;
  mailbox #(iq_t) mq;
  mailbox #(sa_t) ma;
  mailbox #(s_t) ms;
  mailbox mu;
  initial begin
    int x, n;
    iq_t q, r;
    sa_t a, b;
    s_t s, s2;
    Item it;
    cm = new(2);
    cm.put(1);
    cm.put(2);
    fork
      begin cm.put(3); $display("%0t put 3 done", $time); end
      begin #5 cm.get(x); $display("%0t got %0d", $time, x); end
    join
    $display("puts %0d gets %0d num %0d", cm.puts, cm.gets, cm.num());
    base = cm;
    base.get(x);
    $display("base get %0d, gets still %0d", x, cm.gets);
    n = cm.try_get(x);
    $display("try_get %0d %0d num %0d", n, x, cm.num());
    $display("%p", cm);
    pm = new;
    it = new(7);
    pm.put(it);
    void'(pm.try_peek(it));
    $display("peek %0d num %0d", it.v, pm.num());
    sem = new(1);
    sem.get();
    fork
      begin sem.get(); $display("%0t sem acquired", $time); end
      #3 sem.put();
    join
    $display("waits %0d try %0d", sem.waits, sem.try_get());
    mq = new; ma = new; ms = new; mu = new;
    q = '{1, 2};
    mq.put(q);
    q.push_back(3);
    mq.put(q);
    void'(mq.try_peek(r));
    $display("%p %0d", r, mq.num());
    mq.get(r);
    mq.get(r);
    $display("%p %0d %0d", r, mq.num(), mq.try_get(r));
    a[3] = "c";
    ma.put(a);
    a[4] = "d";
    ma.get(b);
    $display("%p %p", a, b);
    s.a = 5; s.q = '{8};
    ms.put(s);
    s.q[0] = 9;
    ms.get(s2);
    $display("%p %p", s, s2);
    mu.put(q);
    mu.put(42);
    mu.get(r);
    mu.get(x);
    $display("%p %0d", r, x);
  end
endmodule
