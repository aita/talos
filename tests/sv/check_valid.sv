// Valid code next to the semantic checks: none of this may be rejected.
`define MSG "a string in a macro"
interface bus_if;
  logic [7:0] data;
endinterface

module sub #(parameter int W = 4, parameter [3:0] V = 4'd3) (input [W-1:0] a, output [W-1:0] y);
  localparam L = W * 2;
  assign y = a ^ V;
endmodule

module top;
  typedef enum logic [1:0] {A = 2'd0, B = 2'd1, C = 2'd2} e_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } s_t;
  typedef class Fwd;

  class Base;
    int x;
    static int count;
    function new(int v); x = v; count++; endfunction
    virtual function int get(int k); return x + k; endfunction
    static function int total(); return count; endfunction
  endclass

  class Derived extends Base;
    function new(int v); super.new(v * 2); endfunction
    virtual function int get(int k); return super.get(k) + 1; endfunction
    extern function int twice(input int a);
  endclass

  function int Derived::twice(input int a);
    return 2 * a + x;
  endfunction

  class Fwd;
    int z = 5;
  endclass

  const int K = 3;
  logic [7:0] v8;
  logic [3:0] y4;
  wire [3:0] w4;
  uwire [1:0] uw;
  logic [7:0] split;
  e_t e;
  s_t s;
  int arr [4];
  int q [$];
  string str;
  real r;
  bus_if bi();
  virtual bus_if vbi;

  sub #(.W(4), .V(4'd5)) u (.a(v8[3:0]), .y(w4));
  assign uw[0] = 1'b1;
  assign uw[1] = 1'b0;
  assign split[3:0] = 4'd9;

  task automatic bump(ref int t, input int by = 1);
    t += by;
  endtask

  function automatic int sum(const ref int a [4]);
    int acc = 0;
    foreach (a[i]) acc += a[i];
    return acc;
  endfunction

  initial begin
    Base b;
    Derived d;
    Fwd f;
    int n;
    const int local_c = 7;
    d = new(3);
    b = d;
    f = new;
    v8 = 8'hA5;
    split[7:4] = 4'd1;
    y4 = v8[5:2];
    y4 = v8[2 +: 4];
    e = B;
    e = e_t'(2);
    s = '{hi: 4'h1, lo: 4'h2};
    arr = '{1, 2, 3, 3};
    q = {1, 2, 3};
    q[$] = 9;
    n = 0;
    bump(n, .by(4));
    bump(.t(n));
    {v8[7:4], y4} = 8'h3C;
    str = `MSG;
    r = 1.5;
    vbi = bi;
    vbi.data = 8'h11;
    L1: begin
      n++;
    end
    case (n)
      6: n = n + K + local_c;
      default: n = -1;
    endcase
    #1;
    $display("%0d %0d %0d %0d", b.get(1), d.twice(2), Base::total(), f.z);
    $display("%h %h %h %0d %h", v8, y4, w4, n, uw);
    $display("%s %h %0d %0d", e.name(), s, sum(arr), q[2]);
    $display("%s %0d %h %h", str, $rtoi(r * 2), bi.data, split);
  end
endmodule
