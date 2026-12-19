// Strings no longer referenced are reclaimed while strings held by
// variables, automatic variables of suspended processes, class objects,
// containers, structs, mailboxes and pending assignments stay intact.
module top;
  typedef struct { string a; int n; string b; } pair_t;
  class Holder;
    string s;
    string arr[3];
    function new(string x);
      s = x;
      foreach (arr[i]) arr[i] = {x, $sformatf("#%0d", i)};
    endfunction
  endclass

  string keep, late;
  string q[$];
  int aa[string];
  pair_t p;
  Holder h;
  mailbox #(string) mb = new;
  int sum;

  // garbage: many distinct strings, most of them dropped at once
  function automatic int churn(int n, string salt);
    string t;
    int c = 0;
    for (int i = 0; i < n; i++) begin
      t = $sformatf("%s-%0d-%0d", salt, i, i * 7);
      t = {t, t, t};
      c += t.len();
    end
    return c;
  endfunction

  task automatic waiter(string mine, int d);
    string local_copy = {mine, "+local"};
    #d;
    $display("waiter %s %0d", local_copy.substr(0, 6), local_copy.len());
  endtask

  initial begin
    keep = {"kept-", {500{"k"}}};
    begin
      string t1, t2;
      t1 = {"queued-", {300{"q"}}};
      q.push_back(t1);
      t2 = {"key-", {400{"a"}}};
      aa[t2] = 7;
    end
    p.a = {"pa-", {200{"x"}}};
    p.b = {"pb-", {250{"y"}}};
    h = new({"holder-", {100{"h"}}});
    mb.put({"mail-", {150{"m"}}});
    fork
      waiter({"forked", {50{"f"}}}, 10);
    join_none
    #1;
    late <= #5 {"late-", {60{"l"}}};
    sum = 0;
    for (int r = 0; r < 3; r++) sum += churn(40000, $sformatf("r%0d", r));
    $display("churn %0d", sum);
    for (int i = 0; i < 120000; i++) begin
      string u;
      u = $sformatf("top%0d", i);
      if (u.len() == 0) $display("?");
    end
    #20;
    $display("keep %s %0d", keep.substr(0, 5), keep.len());
    $display("queue %s %0d", q[0].substr(0, 6), q[0].len());
    foreach (aa[k]) $display("assoc %s %0d %0d", k.substr(0, 4), k.len(), aa[k]);
    $display("struct %s %0d %s %0d", p.a.substr(0, 2), p.a.len(), p.b.substr(0, 2), p.b.len());
    $display("class %s %0d %s", h.s.substr(0, 6), h.s.len(), h.arr[2].substr(h.arr[2].len() - 2, h.arr[2].len() - 1));
    begin
      string m;
      mb.get(m);
      $display("mailbox %s %0d", m.substr(0, 4), m.len());
    end
    $display("late %s %0d", late.substr(0, 4), late.len());
    $finish;
  end
endmodule
