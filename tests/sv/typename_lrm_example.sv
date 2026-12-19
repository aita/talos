// the example of IEEE 1800-2017 20.6.1
typedef bit node;
node [2:0] X;
int signed Y;
package A;
  enum {A,B,C=99} X;
  typedef bit [9:1'b1] word;
endpackage : A
import A::*;
module top;
  typedef struct {node A,B;} AB_t;
  AB_t AB[10];
  A::word w;
  initial begin
    $display("%s", $typename(X));
    $display("%s", $typename(Y));
    $display("%s", $typename(A::X));
    $display("%s", $typename(w));
    $display("%s", $typename(AB));
  end
endmodule
