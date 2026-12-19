// garbage collection inside functions and constructors: arguments and
// return values held by the evaluator survive collections run by a callee,
// and handles are generation-tagged so a reused slot gets a new handle value
class Node;
  int id;
  Node next;
  int data[$];
  function new(int i, int depth = 0);
    id = i;
    data = '{i, i + 1};
    if (depth >= 0) void'(churn(20000));
    if (depth > 0) next = new(i + 1, depth - 1);
  endfunction
  // garbage made inside a function: collected while the function runs
  static function longint churn(int n);
    Node t;
    for (int k = 0; k < n; k++) begin
      t = new_leaf(k);
      t.next = t;
    end
    return t.id;
  endfunction
  static function Node new_leaf(int k);
    Node x = new(k, -1);
    return x;
  endfunction
endclass

class Holder;
  Node c;
endclass

module top;
  Holder h;
  int wakes;
  function automatic int sum2(Node a, Node b);
    return a.id + b.id + a.data[1] + b.data[1];
  endfunction
  function automatic Node make(int i);
    Node n;
    void'(Node::churn(30000));
    n = new(i, -1);
    return n;
  endfunction
  // collections run inside one function call: the slots are reused
  function automatic bit churn_in_function();
    Node t;
    longint hv;
    for (int k = 0; k < 200000; k++) begin
      t = new(k, -1);
      t.next = t;
    end
    hv = t;
    return hv[31:0] < 100000;
  endfunction
  function automatic int len(Node n);
    return n == null ? 0 : 1 + len(n.next);
  endfunction
  function automatic int ids(Node n);
    return n == null ? 0 : n.id + ids(n.next);
  endfunction
  initial begin
    Node a, l;
    longint hv;
    // a constructor (recursive) that collects garbage while it runs
    l = new(100, 5);
    $display("list len %0d ids %0d data %0d", len(l), ids(l), l.next.next.data[1]);
    // the first argument is held while the second one runs a collection
    $display("sum2 %0d", sum2(make(1), make(2)));
    $display("sum2 nested %0d", sum2(make(10), make(make(20).id + 1)));
    // a function return value used directly
    $display("id %0d", make(7).id + make(8).data[0]);
    $display("collected inside a function: %0d", churn_in_function());
    a = make(3);
    hv = a;
    $display("slot reused: %0d", hv[31:0] < 200000);
  end
  // a stored previous value: @(h.c) wakes although the new object may reuse
  // the slot of the old one
  initial begin
    h = new;
    h.c = new(1, -1);
    #1;
    fork
      begin @(h.c); wakes++; $display("h.c changed: %0d", h.c.id); end
    join_none
    #1;
    h.c = null;
    void'(Node::churn(50000));
    h.c = new(2, -1);
    #1 $display("wakes %0d", wakes);
  end
endmodule
