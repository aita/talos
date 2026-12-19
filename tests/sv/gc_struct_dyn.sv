// garbage collection of the containers held by struct members: values in
// variables, automatic variables of suspended threads, queue elements,
// class properties and mailbox messages survive collections; replaced ones
// are collected
module top;
  typedef struct { int id; int q[$]; string tags[int]; } rec_t;
  class Holder; rec_t r; endclass
  class Junk; Junk next; int pad[$]; endclass
  rec_t sv, sq[$];
  Holder h;
  mailbox #(rec_t) mb;
  Junk j;
  task automatic churn(int n);
    repeat (n) begin j = new; j.next = new; j.pad.push_back(1); end
  endtask
  task automatic waiter(output int sum);
    rec_t mine;
    mine.id = 77;
    for (int i = 0; i < 5; i++) mine.q.push_back(i);
    mine.tags[3] = "three";
    #10;
    sum = mine.q.sum() + mine.id;
    $display("waiter %p", mine);
  endtask
  initial begin
    int s;
    mb = new;
    fork waiter(s); join_none
    #1;
    for (int i = 0; i < 3; i++) begin
      rec_t t;
      t.id = i;
      t.q = '{i, i + 1};
      t.tags[i] = $sformatf("t%0d", i);
      sq.push_back(t);
      mb.put(t);
    end
    h = new;
    h.r = sq[1];
    h.r.q.push_back(100);
    sv = sq[2];
    // many writes: the copies they replace become garbage
    for (int i = 0; i < 30000; i++) begin
      sv.q[0] = i;
      if (i % 1000 == 0) churn(500);
    end
    #20;
    $display("sv %p", sv);
    $display("sq %p", sq);
    $display("h %p", h.r);
    while (mb.num() > 0) begin
      rec_t m;
      mb.get(m);
      $display("mb %p", m);
    end
    $display("s %0d", s);
  end
endmodule
