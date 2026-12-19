// enums and typedefs map by their declared base type (IEEE 1800 Annex H):
// integer atoms to C integers, packed bit / logic vectors to svBitVecVal /
// svLogicVecVal arrays even when 8, 16, 32 or 64 bits wide
module top;
  typedef enum bit [7:0] { B0 = 8'h10, B1 = 8'hf0 } eb_t;          // svBitVecVal
  typedef enum bit [63:0] { W0 = 64'h1, W1 = 64'h1_0000_0000 } ew_t; // svBitVecVal[2]
  typedef enum byte { Y0 = -3, Y1 = 5 } ey_t;                       // char
  typedef enum shortint unsigned { S0 = 1000, S1 = 60000 } es_t;    // unsigned short
  typedef int myint_t;
  typedef enum myint_t { M0 = -7, M1 = 9 } em_t;                    // int
  typedef bit [31:0] u32_t;                                         // svBitVecVal
  typedef bit signed [7:0] sb_t;                                    // svBitVecVal
  typedef longint unsigned u64_t;                                   // unsigned long long
`ifndef VERILATOR
  typedef enum logic [15:0] { L0 = 16'h1234, L1 = 16'hbeef } el_t; // svLogicVecVal
  import "DPI-C" function void c_el(input el_t x, output el_t y);
`endif

  import "DPI-C" function eb_t c_eb(input eb_t x, output eb_t y);
  import "DPI-C" function void c_ew(input ew_t x, output ew_t y);
  import "DPI-C" function ey_t c_ey(input ey_t x, output ey_t y);
  import "DPI-C" function es_t c_es(input es_t x);
  import "DPI-C" function em_t c_em(input em_t x);
  import "DPI-C" function u32_t c_u32(input u32_t x, inout u32_t y);
  import "DPI-C" function sb_t c_sb(input sb_t x);
  import "DPI-C" function u64_t c_u64(input u64_t x);
  import "DPI-C" context function int c_calls(input int p);

  export "DPI-C" function sv_locals;
  export "DPI-C" function sv_enum;

  function int sv_locals(input int p, input int r, output int a0);
    a0 = p - r;
    return p * r;
  endfunction
  function eb_t sv_enum(input eb_t p, input ey_t r);
    return eb_t'(p + r);
  endfunction

  initial begin
    eb_t b, b2;
    ew_t w2;
    ey_t y, y2;
    es_t s;
    em_t m;
    u32_t u, b32;
`ifndef VERILATOR
    el_t l2;
    c_el(L0, l2);
    $display("el: %s", l2.name());
`endif
    b = c_eb(B0, b2);
    $display("eb: %s %s", b.name(), b2.name());
    c_ew(W0, w2);
    $display("ew: %s", w2.name());
    y = c_ey(Y0, y2);
    $display("ey: %s %s", y.name(), y2.name());
    s = c_es(S0);
    m = c_em(M0);
    $display("es: %s em: %s", s.name(), m.name());
    u = 32'h10;
    b32 = c_u32(32'hdeadbeef, u);
    $display("u32: %h %h", b32, u);
    $display("sb: %0d", c_sb(-8'sd5));
    $display("u64: %h", c_u64(64'hffff_0000_ffff_0000));
    $display("calls: %0d", c_calls(3));
    $finish;
  end
endmodule
