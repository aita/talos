// garbage collection: objects reachable only through queues, dynamic and
// associative arrays (as elements and as keys), mailboxes, other objects,
// containers inside objects, fixed-size arrays of handles, automatic
// variables of suspended tasks, fork branches and recursive task frames,
// pending non-blocking and delayed assignments survive collections
// triggered by heavy churn
class Item;
  int id;
  int data[$];
  Item next;
  function new(int i);
    id = i;
    data = '{i, i + 1, i + 2};
  endfunction
  function int sum();
    int s = id;
    foreach (data[k]) s += data[k];
    return s;
  endfunction
endclass

class Holder;
  Item items[$];
  Item by_name[string];
  Item lists[$][$];
endclass

module top;
  Item q[$];
  Item dyn[];
  Item aa[int];
  int keyed[Item];
  Item fixed[3];
  Item nested[$][$];
  Holder hold;
  Item chain;
  Item nb, dl;
  mailbox #(Item) mb = new;
  mailbox untyped = new;
  Item junk;
  int ok = 1;

  task automatic churn(int n);
    repeat (n) begin
      junk = new(-1);
      junk.next = new(-2);
      junk.next.next = junk;  // a cycle
    end
  endtask

  task automatic check(Item it, int id, string what);
    if (it == null || it.id != id || it.sum() != 4 * id + 3) begin
      $display("FAIL %s: expected id %0d", what, id);
      ok = 0;
    end
  endtask

  // a suspended automatic frame holds the only reference
  task automatic keeper(int id, output int sum);
    Item local_it = new(id);
    #5;
    sum = local_it.sum();
  endtask

  // the caller's frames of a recursive timing-free task
  task automatic rec(int d, output int s);
    Item mine = new(200 + d);
    if (d > 0) rec(d - 1, s);
    else begin
      s = 0;
      churn(30000);
    end
    s += mine.sum();
  endtask

  int ksum, rsum;
  int forked_sum;

  initial begin
    Item t;
    for (int i = 0; i < 4; i++) begin
      t = new(i);
      q.push_back(t);
    end
    dyn = new[2];
    dyn[0] = new(10);
    dyn[1] = new(11);
    aa[5] = new(20);
    aa[-7] = new(21);
    t = new(30);
    keyed[t] = 30;
    fixed[1] = new(40);
    nested = '{'{}, '{}};
    t = new(50);
    nested[1].push_back(t);
    hold = new;
    t = new(60);
    hold.items.push_back(t);
    t = new(61);
    hold.by_name["x"] = t;
    t = new(62);
    hold.lists.push_back('{});
    hold.lists[0].push_back(t);
    chain = new(70);
    chain.next = new(71);
    chain.next.next = new(72);
    t = new(80);
    mb.put(t);
    t = new(81);
    untyped.put(t);
    t = null;
    // only a pending non-blocking assignment refers to these
    nb <= new(90);
    dl <= #3 new(91);
    fork
      keeper(100, ksum);
      begin : branch
        automatic Item mine = new(110);
        #4;
        forked_sum = mine.sum();
      end
    join_none
    churn(30000);
    #1;
    churn(30000);
    #6;
    churn(30000);
    rec(2, rsum);
    if (rsum != 2421) begin $display("FAIL recursive task frames %0d", rsum); ok = 0; end
    foreach (q[i]) check(q[i], i, "queue");
    check(dyn[0], 10, "dyn");
    check(dyn[1], 11, "dyn");
    check(aa[5], 20, "assoc");
    check(aa[-7], 21, "assoc");
    foreach (keyed[k]) check(k, 30, "assoc key");
    check(fixed[1], 40, "fixed array");
    check(nested[1][0], 50, "nested queue");
    check(hold.items[0], 60, "queue in object");
    check(hold.by_name["x"], 61, "assoc in object");
    check(hold.lists[0][0], 62, "nested queue in object");
    check(chain.next.next, 72, "object chain");
    mb.get(t);
    check(t, 80, "mailbox");
    begin
      Item u;
      untyped.get(u);
      check(u, 81, "untyped mailbox");
    end
    check(nb, 90, "nba");
    check(dl, 91, "delayed nba");
    if (ksum != 4 * 100 + 3) begin $display("FAIL task frame %0d", ksum); ok = 0; end
    if (forked_sum != 4 * 110 + 3) begin $display("FAIL fork local %0d", forked_sum); ok = 0; end
    $display("gc roots ok=%0d", ok);
  end
endmodule
