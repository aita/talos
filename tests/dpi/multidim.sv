// multi-dimensional open arrays, open packed dimensions (Annex H), array
// arguments of exported functions, svGetCallerInfo at the call site
module top;
  import "DPI-C" function void m_info(input int a[][]);
  import "DPI-C" function int m_sum2(input int a[][]);
  import "DPI-C" function void m_set2(inout int a[][], input int k);
  import "DPI-C" function int m_sum3(input byte a[][][]);
  import "DPI-C" function void m_logic2(inout logic [7:0] a[][]);
`ifndef VERILATOR
  // open packed dimensions (Verilator 5.020 does not parse them)
  import "DPI-C" function int p_bits(input bit [] v);
  import "DPI-C" function void p_inv(inout logic [] v);
  import "DPI-C" function int p_arr(input bit [] v[]);
`endif
  import "DPI-C" context function void c_call_exports(input int a[]);
  import "DPI-C" context function void c_where();
  export "DPI-C" function sv_sum4;
  export "DPI-C" function sv_fill3;
`ifndef VERILATOR
  // Verilator 5.020 fails on exported functions with open array formals
  export "DPI-C" function sv_open_sum;
`endif

  int m[2][3];
  int r[3:2][0:1];
  byte b3[2][2][2];
  logic [7:0] l2[1:0][2];
  bit [11:4] p8 = 8'hA5;
  bit [39:0] p40 = 40'h12_3456_789A;
  logic [5:0] lp = 6'b10xz01;
  bit [2:0] pa[4] = '{3'd1, 3'd2, 3'd3, 3'd7};
  int fx[3];

  function int sv_sum4(input int a[4]);
    return a[0] + a[1] + a[2] + a[3];
  endfunction
  function void sv_fill3(output int a[3], input int base);
    foreach (a[i]) a[i] = base + i;
  endfunction
`ifndef VERILATOR
  function int sv_open_sum(input int a[]);
    int s = 0;
    foreach (a[i]) s += a[i] * (i + 1);
    return s;
  endfunction
`endif

  initial begin
    foreach (m[i, j]) m[i][j] = 10 * i + j;
    m_info(m);
    $display("sum2: %0d", m_sum2(m));
    m_set2(m, 7);
    $display("set2: %0d %0d %0d / %0d %0d %0d", m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2]);
    foreach (r[i, j]) r[i][j] = i * 100 + j;
    m_info(r);
    $display("sum2 r: %0d", m_sum2(r));
    foreach (b3[i, j, k]) b3[i][j][k] = byte'(i * 4 + j * 2 + k);
    $display("sum3: %0d", m_sum3(b3));
`ifndef VERILATOR
    foreach (l2[i, j]) l2[i][j] = 8'h10 * i + j;
    l2[0][1] = 8'b1x0z_0000;
    m_logic2(l2);
    $display("logic2: %b %b %b %b", l2[1][0], l2[1][1], l2[0][0], l2[0][1]);
`endif
`ifndef VERILATOR
    $display("p_bits: %0d", p_bits(p8));
    $display("p_bits 40: %0d", p_bits(p40));
    p_inv(lp);
    $display("p_inv: %b", lp);
    $display("p_arr: %0d", p_arr(pa));
`endif
    fx = '{5, 6, 7};
    c_call_exports(fx);
    c_where();
    c_where();
    $finish;
  end
endmodule
