// $typename per IEEE 1800-2017 20.6.1: keyword types, typedef names of
// enum/struct/union (scope-qualified), anonymous enum/struct, arrays
package P; typedef enum {X1,X2=5} pe_t; typedef bit [9:1] word; endpackage
typedef bit node;
typedef enum {A,B,C=99} en_t;
typedef enum logic [1:0] {L0,L1} le_t;
typedef struct {node a,b;} ab_t;
typedef struct packed {logic [3:0] x; bit y;} pk_t;
typedef union {int i; real r;} un_t;
class C1; endclass
module top;
  node [2:0] X; int signed Y; ab_t AB[10]; en_t e; le_t le; pk_t pk; un_t un; C1 c;
  enum {Q,R} anon; struct {int a; byte b;} sa;
  shortreal sr; realtime rt; real r; byte by; int i; shortint si; longint li; integer ig; time tm;
  bit b1; logic l1; reg [3:0] rg; logic signed [3:0] ls; bit unsigned [3:0] bu; string s; chandle ch; event ev;
  en_t ea [3:0]; en_t [1:0] pea; int ua [4]; int qq[$]; int da[]; int aa[string]; byte by2 [2][3];
  P::word w; P::pe_t pe;
  task automatic t(int a[4]); $display("arg %s", $typename(a)); endtask
  initial begin
    $display("%s", $typename(X)); $display("%s", $typename(Y)); $display("%s", $typename(AB));
    $display("%s", $typename(AB[1])); $display("%s", $typename(e)); $display("%s", $typename(le));
    $display("%s", $typename(pk)); $display("%s", $typename(un)); $display("%s", $typename(c));
    $display("%s", $typename(anon)); $display("%s", $typename(sa));
    $display("%s", $typename(sr)); $display("%s", $typename(rt)); $display("%s", $typename(r));
    $display("%s", $typename(by)); $display("%s", $typename(i)); $display("%s", $typename(si));
    $display("%s", $typename(li)); $display("%s", $typename(ig)); $display("%s", $typename(tm));
    $display("%s", $typename(b1)); $display("%s", $typename(l1)); $display("%s", $typename(rg));
    $display("%s", $typename(ls)); $display("%s", $typename(bu)); $display("%s", $typename(s));
    $display("%s", $typename(ch)); $display("%s", $typename(ev));
    $display("%s", $typename(ea)); $display("%s", $typename(pea)); $display("%s", $typename(ua));
    $display("%s", $typename(qq)); $display("%s", $typename(da)); $display("%s", $typename(aa));
    $display("%s", $typename(by2)); $display("%s", $typename(w)); $display("%s", $typename(pe));
    $display("%s", $typename(P::word)); $display("%s", $typename(P::pe_t));
    $display("%s", $typename(node)); $display("%s", $typename(ab_t)); $display("%s", $typename(shortreal));
    $display("%s", $typename(int unsigned)); $display("%s", $typename(byte unsigned));
    t(ua); $finish;
  end
endmodule
