// assignment patterns and unpacked array concatenations for fixed-size
// unpacked arrays: nesting, keys, defaults, replication; slices and
// sub-arrays; continuous assignments of whole arrays
module top;
  typedef struct { int a; int b; } ab_t;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } pab_t;
  typedef struct packed { pab_t p; pab_t q; } pq_t;
  int ua2[2][3];
  int n[1:2][1:6] = '{2{'{3{4, 5}}}};
  ab_t ms[1:0] = '{'{0, 1}, '{2, 3}};
  ab_t one;
  int ua[4] = '{3: 30, default: 1};
  int sw[0:1];
  bit arr_a[7:0], arr_b[7:0];
  int A[2][3][4], B[2][3][4];
  wire [3:0] w[1:3];
  wire [3:0] wd[0:1] = '{4'h1, 4'h2};
  logic [5:0] x6 = 6'b010110;
  pq_t pq;
  logic [3:0] pv;
  int c = 3;
  assign w = '{4'hf, x6, 3'b101};

  initial begin
    ua2 = '{'{0, 1, 2}, {3, 4, 5}};
    foreach (ua2[i, j]) $write("%0d ", ua2[i][j]);
    $display;
    ua2 = '{default: '{default: 9}};
    foreach (ua2[i, j]) $write("%0d ", ua2[i][j]);
    $display;
    ua2 = '{1: '{2: 7, default: 6}, default: 8};
    foreach (ua2[i, j]) $write("%0d ", ua2[i][j]);
    $display;
    $display("%0d %0d %0d", n[1][1], n[2][6], n[2][5]);
    $display("%p %p", ms, ua);
    ua = '{0:1, 1:2, default:3};
    $display("%p", ua);
    one = '{default: 1, int: 2};
    $display("%p", one);
    one = '{int: 0, b: 5};
    $display("%p", one);
    sw = '{11, 22};
    sw = '{sw[1], sw[0]};
    $display("%p", sw);
    pq = '{q: '{default: 4'h1}, default: 4'h2};
    $display("%h", pq);
    pv = '{2{1'b1, 1'b0}};
    $display("%b", pv);
    arr_a = '{1, 1, 1, 1, 0, 0, 0, 0};
    arr_b = '{0, 0, 0, 0, 1, 1, 1, 1};
    $display("%0d %0d", arr_a[7:4] == arr_b[3:0], arr_a[7:4] != arr_b[3:0]);
    arr_b[6:4] = arr_a[2:0];
    $display("%p", arr_b);
    arr_b[1 +: 3] = arr_a[c +: 3];
    $display("%p", arr_b);
    A[0][2] = '{5, 6, 7, 8};
    B[1][1] = A[0][2];
    $display("%0d %0d %0d %0d", B[1][1][0], B[1][1][1], B[1][1][2], B[1][1][3]);
    #1 $display("%h %h %h %h %h", w[1], w[2], w[3], wd[0], wd[1]);
  end
endmodule
