// Long strings (more than 2048 characters) in class properties, queues,
// dynamic and associative arrays (as elements and keys), structs, mailboxes,
// function arguments and results, and through $sscanf.
module top;
  typedef struct { int id; string name; byte tag; } rec_t;

  class Node;
    string name;
    string tags[$];
    function new(string n);
      name = n;
    endfunction
    function string describe();
      return {name.substr(0, 3), "/", $sformatf("%0d", name.len())};
    endfunction
  endclass

  function automatic string mk(string unit, int n);
    string r;
    for (int i = 0; i < n; i++) r = {r, unit};
    return r;
  endfunction

  function automatic int csum(string s);
    int c = 0;
    foreach (s[i]) c = (c * 31 + s[i]) & 32'h7fffffff;
    return c;
  endfunction

  task automatic grow(inout string s, input string add, output int len);
    s = {s, add};
    len = s.len();
  endtask

  string q[$];
  string da[];
  int aa[string];
  string sa[string];
  rec_t r, r2;
  rec_t rq[$];
  Node nd;
  mailbox #(string) mb;
  string s, t, key;
  int n, n2;

  initial begin
    s = mk("abcdefghij", 500);            // 5000 characters
    nd = new(s);
    nd.tags.push_back(mk("T", 3000));
    $display("class %0d %0d %s", nd.name.len(), nd.tags[0].len(), nd.describe());
    q.push_back(s);
    q.push_back({s, s});
    q.push_front("short");
    $display("queue %0d %0d %0d %0d", q.size(), q[0].len(), q[1].len(), q[2].len());
    q.sort();
    $display("sorted %0d %0d %0d", q[0].len(), q[1].len(), q[2].len());
    da = new[3];
    da[2] = mk("z", 2500);
    $display("dyn %0d %0d", da[0].len(), da[2].len());
    // long keys
    aa[s] = 1;
    aa[{s, "x"}] = 2;
    aa["k"] = 3;
    $display("assoc %0d %0d %0d %0d", aa.size(), aa[s], aa[{s, "x"}], aa.exists({s, "y"}));
    if (aa.first(key)) $display("first key len %0d", key.len());
    if (aa.last(key)) $display("last key %s", key);
    sa[s] = {s, s};
    $display("assoc val %0d", sa[s].len());
    // struct members
    r.id = 5; r.name = mk("Q", 4000); r.tag = 8'h41;
    r2 = r;
    r2.name = {r2.name, "!"};
    rq.push_back(r2);
    $display("struct %0d %0d %0d %c %0d", r.id, r.name.len(), r2.name.len(), r2.tag, rq[0].name.len());
    // mailbox
    mb = new;
    mb.put(s);
    mb.put(mk("m", 3333));
    mb.get(t);
    $display("mailbox %0d %0d", t.len(), mb.num());
    mb.get(t);
    $display("mailbox %0d %s", t.len(), t.substr(0, 2));
    // task arguments
    t = mk("ab", 1500);
    grow(t, mk("cd", 1500), n);
    $display("task %0d %0d %s", n, t.len(), t.substr(2998, 3001));
    // $sscanf / $sformatf round trip of a long word
    s = mk("w", 2600);
    n = $sscanf({s, " 42"}, "%s %d", t, n2);
    $display("sscanf %0d %0d %0d", n, t.len(), n2);
    // equality, inside and case on long strings
    t = mk("abcdefghij", 500);
    $display("eq %0d %0d", t == nd.name, t inside {"a", nd.name});
    case (t)
      "x": $display("case x");
      nd.name: $display("case long");
      default: $display("case default");
    endcase
    $display("csum %0d %0d", csum(nd.name), csum(q[2]));
    $finish;
  end
endmodule
