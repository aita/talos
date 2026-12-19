// Copy-out of output/inout arguments is an assignment (IEEE 1800-2017
// 13.5): sign extension of a signed formal, real/integral conversion, a
// character of a string as the actual, bounded queues (7.10.5); a
// compound assignment evaluates its target once (11.4.1); the index
// argument of first/last/next/prev (7.9.8).
module t;
  class C;
    C child;
    bit [3:0] two;
    function void put(output byte b);
      b = "Q";
    endfunction
    function int fput(output byte b);
      b = "R";
      return 3;
    endfunction
  endclass

  task automatic tk(input logic signed [7:0] a, output logic signed [7:0] s,
                    output logic [15:0] w, inout logic [3:0] c);
    s = a;
    w = 16'hABCD;
    c = c + 1;
  endtask

  function automatic int fn(input logic signed [7:0] a, output logic signed [7:0] s);
    s = a;
    return 1;
  endfunction

  task automatic tr(output real r, output int i, output logic signed [3:0] s);
    r = 2.7;
    i = -3;
    s = -2;
  endtask

  task automatic put_byte(input byte a, output byte v);
    v = a;
  endtask

  function automatic int fbyte(input byte a, output byte v);
    v = a;
    return 5;
  endfunction

  task automatic local_str();
    string s;
    s = "abc";
    put_byte("Z", s[2]);
    $display("local %s", s);
  endtask

  typedef int pair_t[$:1];
  function int send(output int q[$]);
    q = '{4, 7, 12};
    return q.size();
  endfunction
  function automatic int append(inout int q[$]);
    q.push_back(12);
    return q.size();
  endfunction

  C obj, middle, repl;
  function logic [7:0] replace_child();
    obj.child = repl;
    return 8'h11;
  endfunction

  logic signed [15:0] s16;
  logic [3:0] w4;
  logic [7:0] c8, u8;
  logic [7:0] arr[2];
  logic [1:0] two;
  logic [5:0] six;
  int ii, r;
  real rr;
  string gs;
  pair_t dst;
  int a[int];
  longint w[longint];
  longint lk;
  int ik;
  byte b;

  initial begin
    c8 = 8'hFF;
    tk(-3, s16, w4, c8);
    $display("%h %h %h", s16, w4, c8);
    s16 = 0;
    r = fn(-5, s16);
    $display("%h", s16);
    r = fn(-5, {two, six});
    $display("%b %b", two, six);

    tr(ii, rr, u8);
    $display("%0d %f %h", ii, rr, u8);
    tr(rr, ii, arr[1]);
    $display("%f %0d %h", rr, ii, arr[1]);

    local_str();
    gs = "abc";
    put_byte("Z", gs[0]);
    $display("%s", gs);
    r = fbyte("Y", gs[1]) + 1;
    $display("%s %0d", gs, r);
    obj = new;
    obj.put(gs[2]);
    $display("%s", gs);
    r = obj.fput(gs[0]);
    $display("%s %0d", gs, r);

    r = send(dst);
    $display("%0d %p", r, dst);
    dst = '{1, 2};
    r = append(dst);
    $display("%0d %p", r, dst);

    middle = new;
    repl = new;
    obj.child = middle;
    obj.two = 3;
    middle.two = 4;
    repl.two = 9;
    {obj.child.two, obj.two} += replace_child();
    $display("%h %h %h", obj.two, middle.two, repl.two);

    a[-5] = 1; a[0] = 2; a[3] = 3; a[300] = 4;
    r = a.first(lk);
    $display("%0d %0d", r, lk);
    lk = -3;
    r = a.next(lk);
    $display("%0d %0d", r, lk);
    lk = 100;
    r = a.prev(lk);
    $display("%0d %0d", r, lk);
    lk = 64'sh1_0000_012c;
    r = a.next(lk);
    $display("%0d %0h", r, lk);
    b = 0;
    r = a.last(b);
    $display("%0d %0d", r, b);
    r = a.first(b);
    $display("%0d %0d", r, b);
    w[64'sh1_0000_0005] = 1; w[-2] = 2;
    r = w.last(ik);
    $display("%0d %0d", r, ik);
    r = w.first(ik);
    $display("%0d %0d", r, ik);
  end
endmodule
