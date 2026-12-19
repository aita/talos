// the type operator (IEEE 1800-2017 6.23): type references in
// declarations, casts, comparisons and case statements
module top #(parameter type T = type(logic [11:0]));
  real a = 4.76, b = 0.74;
  logic [3:0] n = 4'd9;
  byte by = -3;
  typedef struct packed { logic [3:0] hi, lo; } p_t;
  p_t p = 8'h5a;
  var type(a + b) c;
  type(n) m;
  type(p) q;
  var type(by) d;
  initial begin
    c = a + b;
    m = 4'hf;
    q = p;
    d = by;
    $display("%f %0d %h %0d %0d", c, m, q.hi, d, $bits(type(n)));
    $display("%0d", type(n)'(5'd20));
    $display("%0d", type(by)'(200));
    if (type(T) == type(logic [11:0])) $display("T matches");
    if (type(T) != type(logic [12:0])) $display("T differs");
    if (type(T) === type(logic [11:0]) && type(T) !== type(bit [11:0])) $display("case equality");
    if (type(n) == type(logic [3:0])) $display("n is logic [3:0]");
    if (type(p) == type(p_t)) $display("p is p_t");
    if (type(by) != type(int)) $display("byte is not int");
    case (type(T))
      type(int), type(bit [11:0]): $display("wrong");
      type(logic [11:0]): $display("case matched");
      default: $display("default");
    endcase
    case (type(c))
      type(int): $display("wrong");
      default: $display("c is not int");
    endcase
  end
endmodule
