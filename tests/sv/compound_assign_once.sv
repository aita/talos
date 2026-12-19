// compound assignments evaluate the target's indices once; string
// characters and two-state container elements in concatenation targets
module top;
  logic [7:0] a[];
  logic [7:0] q[$];
  bit [3:0] b[];
  logic [7:0] value;
  string s;
  int calls, idx;
  integer ix;
  logic [7:0] m[4];

  function int f();
    calls++;
    return 1;
  endfunction

  function byte g();
    idx = 2;
    return 1;
  endfunction

  initial begin
    a = new[2];
    q = '{8'h00};
    b = new[2];
    calls = 0;
    m[1] = 8'h10;
    m[f()] += 8'h01;
    m[f()]++;
    {a[f()], q[0]} = 16'h1234;
    {a[f()], q[0]} += 16'h0101;
    $display("%h %h %h %0d", m[1], a[1], q[0], calls);
    {b[0], a[0], b[1]} = 16'bx1z0_10xz_01zx_z0x1;
    $display("%b %b %b", b[0], a[0], b[1]);
    s = "abc";
    idx = 1;
    s[idx] += g();
    $display("%s", s);
    {s[0], s[2]} = 16'h7879;
    $display("%s", s);
    {s[0], s[2]} += 16'h0101;
    $display("%s", s);
    ix = 'x;
    s[ix] = "q";
    $display("%s %0d", s, s[ix]);
  end
endmodule
