// chained enum methods; string substr out of range gives ""
module t;
  typedef enum {A, B=5, C, D=10} e_t;
  e_t e;
  string s;
  initial begin
    e = A;
    $display("%s %s %s", e.name(), e.next().name(), e.prev().name());
    $display("%s %s", e.next().next().name(), e.next(2).prev().name());
    $display("%s %s", e.first().name(), e.last().name());
    $display("%s", e.last().next().name());
    s = "abc";
    $display("[%s] [%s] [%s] [%s]", s.substr(1,5), s.substr(2,1), s.substr(-1,1), s.substr(0,2));
    $display("[%s]", s.substr(2,2));
  end
endmodule
