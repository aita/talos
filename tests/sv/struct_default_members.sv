// default member values in unpacked structs (IEEE 1800-2017 7.2.2): the
// initial value of variables of the type, overridden by an initializer
module top;
  parameter c = 4'h5;
  typedef struct {
    bit [3:0] lo = c;
    logic [3:0] mid;
    int n = c * 2;
  } s_t;
  typedef struct {
    s_t in;
    byte b = 8'h7f;
  } o_t;
  s_t a;
  s_t arr [2];
  s_t ini = '{1, 2, 3};
  o_t o;
  struct { int x = 7; } anon;
  task automatic t();
    s_t loc;
    $display("auto %h %b %0d", loc.lo, loc.mid, loc.n);
    loc.lo = 1;
  endtask
  initial begin
    $display("%h %b %0d", a.lo, a.mid, a.n);
    $display("%h %h %0d", arr[1].lo, arr[0].lo, arr[1].n);
    $display("%h %h %0d", ini.lo, ini.mid, ini.n);
    $display("%h %0d %h", o.in.lo, o.in.n, o.b);
    $display("%0d", anon.x);
    t();
    t();
  end
endmodule
